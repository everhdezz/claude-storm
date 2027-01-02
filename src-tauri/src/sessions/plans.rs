//! Queue of approved plans: a chat plans, the plan waits in its project's queue and another chat runs
//! it when there is room. ClaudeStorm picks where each plan works (main checkout or worktree, see
//! `place`) and, once Claude reports it finished, tests the result and merges it (see `verify`).

mod place;
mod verify;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use chrono::Utc;
use serde::Serialize;
use serde_json::{json, Value};
use tauri::{AppHandle, Manager, Runtime};

use crate::commands::sessions::{create_session, NewSession};
use crate::error::{AppError, AppResult};
use crate::git::run_git;
use crate::i18n::tr;
use crate::models::*;
use crate::sessions::history::History;
use crate::sessions::manager::{emit_session, SessionManager};
use crate::sessions::stream::ChatItem;
use crate::store::{find_project_mut, Store};
use crate::sessions::manager::{attachments_dir, copy_attachments, with_attachment_list, worktree_dir, ChatDelivery};
use crate::sessions::worktree;
use place::{decide, free_disk, free_memory_percent, main_busy, repo_facts, Decision, RepoFacts};
pub use verify::spawn_verify;

pub const PLANS_CHANGED: &str = "plans-changed";

/// With less memory than this available, no plan starts next to other work.
const MIN_FREE_MEMORY_PERCENT: u64 = 15;

/// Only one scheduling pass at a time, so two of them never start the same plan.
static TICK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// How a turn of a chat ended.
pub enum Outcome {
    Finished,
    Stopped,
    Failed(String),
}

/// The queue of a project as the UI shows it.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanQueue {
    pub project_id: String,
    pub paused: bool,
    pub plans: Vec<PlanTask>,
}

// ---------------------------------------------------------------------------------------------
// Store helpers

pub fn queue_of(store: &Store, project_id: &str) -> PlanQueue {
    store.read(|d| PlanQueue {
        project_id: project_id.into(),
        paused: d.projects.iter().find(|p| p.id == project_id).is_some_and(|p| p.queue_paused),
        plans: d.plans.iter().filter(|p| p.project_id == project_id).cloned().collect(),
    })
}

pub fn emit<R: Runtime>(app: &AppHandle<R>, project_id: &str) {
    crate::events::emit_project(app, project_id, PLANS_CHANGED, &queue_of(&app.state::<Store>(), project_id));
}

pub fn plan(store: &Store, id: &str) -> AppResult<PlanTask> {
    store.read(|d| d.plans.iter().find(|p| p.id == id).cloned()).ok_or_else(|| AppError::NotFound(format!("plan {id}")))
}

/// Changes a plan, saves it and tells the windows.
pub fn update<R: Runtime>(app: &AppHandle<R>, id: &str, f: impl FnOnce(&mut PlanTask)) -> AppResult<PlanTask> {
    let updated = app.state::<Store>().write(|d| {
        let plan = d.plans.iter_mut().find(|p| p.id == id).ok_or_else(|| AppError::NotFound(format!("plan {id}")))?;
        f(plan);
        Ok(plan.clone())
    })?;
    emit(app, &updated.project_id);
    Ok(updated)
}

fn text_path(store: &Store, id: &str) -> PathBuf {
    store.dir().join("plans").join(format!("{id}.md"))
}

/// The Markdown of a plan.
pub fn text(store: &Store, id: &str) -> AppResult<String> {
    Ok(std::fs::read_to_string(text_path(store, id))?)
}

pub fn write_text(store: &Store, id: &str, text: &str) -> AppResult<()> {
    let path = text_path(store, id);
    std::fs::create_dir_all(path.parent().expect("plans folder"))?;
    Ok(std::fs::write(path, text)?)
}

pub fn remove<R: Runtime>(app: &AppHandle<R>, id: &str) -> AppResult<()> {
    let store = app.state::<Store>();
    let gone = plan(&store, id)?;
    store.write(|d| {
        d.plans.retain(|p| p.id != id);
        Ok(())
    })?;
    let _ = std::fs::remove_file(text_path(&store, id));
    emit(app, &gone.project_id);
    Ok(())
}

pub fn set_paused<R: Runtime>(app: &AppHandle<R>, project_id: &str, paused: bool) -> AppResult<()> {
    app.state::<Store>().write(|d| {
        find_project_mut(d, project_id)?.queue_paused = paused;
        Ok(())
    })?;
    emit(app, project_id);
    tick(app);
    Ok(())
}

/// Nothing survives a restart: plans that were running need the user, and queues wait for them.
pub fn after_restart(data: &mut AppData) {
    let mut paused = HashSet::new();
    for plan in &mut data.plans {
        match plan.status {
            PlanStatus::Queued => {
                plan.ready = true;
                plan.forced = false;
            }
            PlanStatus::Running => {
                plan.status = PlanStatus::NeedsYou;
                plan.phase = None;
                plan.note = Some(tr("ClaudeStorm was closed while it was running.", "ClaudeStorm se cerró mientras corría."));
            }
            _ => continue,
        }
        paused.insert(plan.project_id.clone());
    }
    for project in data.projects.iter_mut().filter(|p| paused.contains(&p.id)) {
        project.queue_paused = true;
    }
}

/// True while a project has plans being run, tested or merged.
pub fn has_running(store: &Store, project_id: &str) -> bool {
    store.read(|d| d.plans.iter().any(|p| p.project_id == project_id && p.status == PlanStatus::Running))
}

/// Whether a chat made or runs a plan that is not settled yet.
pub fn holds_open_plan(data: &AppData, session_id: &str) -> bool {
    data.plans.iter().any(|p| p.is_open() && (p.origin_session_id == session_id || p.session_id.as_deref() == Some(session_id)))
}

/// Plans whose half-done work sits in their repos.
fn is_active(p: &PlanTask) -> bool {
    matches!(p.status, PlanStatus::Running | PlanStatus::NeedsYou) || (p.status == PlanStatus::Failed && p.place == Some(PlaceChoice::Main))
}

// ---------------------------------------------------------------------------------------------
// From a chat to the queue

/// Title of a plan: its first heading (without the "Plan:" some start with) or, failing that, its first line.
fn title_of(markdown: &str) -> Option<String> {
    let short = |text: &str, max: usize| {
        let item = text.trim_start_matches(|c: char| c.is_ascii_digit());
        let item = [". ", ") ", "- ", "* "].iter().find_map(|marker| item.strip_prefix(marker)).unwrap_or(text);
        let clean = item.replace(['*', '`'], "");
        let clean = clean.strip_prefix("Plan:").unwrap_or(&clean).trim().to_string();
        // A bare "# Plan" says nothing.
        (!clean.is_empty() && !clean.eq_ignore_ascii_case("plan")).then(|| clean.chars().take(max).collect())
    };
    let heading = markdown.lines().find_map(|l| l.trim().strip_prefix("# ")).and_then(|l| short(l, 120));
    // Without one, its first line of text: a chat may queue several plans, so its own title would not tell them apart.
    heading.or_else(|| markdown.lines().map(str::trim).filter(|l| !l.starts_with('#')).find_map(|l| short(l, 80)))
}

/// Files of the project's repos a plan names with their path.
fn files_in_text(markdown: &str, repos: &[&Repo]) -> Vec<PlanFile> {
    let re = regex::Regex::new(r"[\w@.\-]+(?:/[\w@.\-\[\]]+)*\.\w+").expect("valid regex");
    let mut found = Vec::new();
    for path in re.find_iter(markdown).map(|m| m.as_str().trim_start_matches("./")) {
        for repo in repos {
            let relative = path.strip_prefix(&format!("{}/", repo.name)).unwrap_or(path);
            let file = PlanFile { repo_id: repo.id.clone(), path: relative.into() };
            if !relative.contains("..") && Path::new(&repo.path).join(relative).is_file() && !found.contains(&file) {
                found.push(file);
            }
        }
    }
    found
}

/// Whether a chat's plan can go to the queue: a chat with its own branch must implement it there.
pub fn can_queue(session: &Session) -> bool {
    session.plan_id.is_none() && session.branch.is_none() && !session.repo_ids.is_empty()
}

/// Puts the plan a chat proposed in its project's queue. It waits until that chat ends its turn,
/// which it uses to hand the plan over (`plan_handoff`).
pub fn enqueue<R: Runtime>(app: &AppHandle<R>, session: &Session, input: &Value) -> AppResult<PlanTask> {
    if !can_queue(session) {
        return Err(AppError::msg("This chat's plan cannot be queued: it has its own branch or no repos."));
    }
    let store = app.state::<Store>();
    let markdown = input
        .get("plan")
        .and_then(Value::as_str)
        .map(str::to_string)
        .or_else(|| input.get("planFilePath").and_then(Value::as_str).and_then(|p| std::fs::read_to_string(p).ok()))
        .filter(|p| !p.trim().is_empty())
        .ok_or_else(|| AppError::msg("The plan is empty."))?;
    let project = store.project(&session.project_id)?;
    let repos: Vec<&Repo> = project.repos.iter().filter(|r| session.repo_ids.contains(&r.id)).collect();
    let base_commits = repos.iter().filter_map(|r| Some((r.id.clone(), head(Path::new(&r.path))?))).collect();
    let task = PlanTask {
        id: new_id(),
        project_id: project.id.clone(),
        title: title_of(&markdown).unwrap_or_else(|| session.title.clone()),
        origin_session_id: session.id.clone(),
        session_id: None,
        repo_ids: session.repo_ids.clone(),
        files: files_in_text(&markdown, &repos),
        account_id: session.account_id.clone(),
        model: session.model.clone(),
        permission_mode: "auto".into(),
        place_choice: PlaceChoice::Auto,
        place: None,
        place_reason: None,
        context_choice: ContextChoice::Auto,
        needs_conversation: false,
        brief: None,
        checks: Vec::new(),
        after: None,
        base_commits,
        snapshots: HashMap::new(),
        status: PlanStatus::Queued,
        phase: None,
        ready: false,
        forced: false,
        reported_done: false,
        resumed_from: None,
        previous_snapshots: HashMap::new(),
        fix_attempts: 0,
        waiting: None,
        note: None,
        created_at: Utc::now(),
        started_at: None,
        finished_at: None,
    };
    write_text(&store, &task.id, &markdown)?;
    store.write(|d| {
        d.plans.push(task.clone());
        Ok(())
    })?;
    emit(app, &project.id);
    Ok(task)
}

/// `plan_handoff`: what the planning chat knows about the plan it just queued.
pub fn handoff<R: Runtime>(app: &AppHandle<R>, me: &Session, project: &Project, args: &Value) -> AppResult<String> {
    let store = app.state::<Store>();
    let id = args.get("plan").and_then(Value::as_str).unwrap_or_default();
    let task = plan(&store, id)?;
    if task.origin_session_id != me.id || task.status != PlanStatus::Queued {
        return Err(AppError::msg("That plan is not one this chat has in the queue."));
    }
    // Claude often says the folder's name instead of the repo's.
    let folder = |r: &Repo| Path::new(&r.path).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let find = |name: &str| {
        let name = name.trim_end_matches('/');
        let named = project.repos.iter().find(|r| r.name.eq_ignore_ascii_case(name) || r.id == name || r.path == name);
        named.or_else(|| project.repos.iter().find(|r| folder(r).eq_ignore_ascii_case(name))).ok_or_else(|| {
            let names: Vec<&str> = project.repos.iter().map(|r| r.name.as_str()).collect();
            AppError::msg(format!("No repo named \"{name}\" in this project. Its repos: {}.", names.join(", ")))
        })
    };
    let list = |key: &str| args.get(key).and_then(Value::as_array).cloned().unwrap_or_default();
    let mut wanted: HashSet<String> = HashSet::new();
    for name in list("repos").iter().filter_map(Value::as_str) {
        wanted.insert(find(name)?.id.clone());
    }
    let pairs = |key: &str, field: &str| -> AppResult<Vec<(&Repo, String)>> {
        list(key)
            .iter()
            .map(|item| {
                let repo = find(item.get("repo").and_then(Value::as_str).unwrap_or_default())?;
                let value = item.get(field).and_then(Value::as_str).map(str::trim).filter(|v| !v.is_empty());
                Ok((repo, value.ok_or_else(|| AppError::msg(format!("{field} is empty in {key}.")))?.to_string()))
            })
            .collect()
    };
    let mut files = Vec::new();
    for (repo, path) in pairs("files", "path")? {
        let path = path.strip_prefix(repo.path.as_str()).unwrap_or(&path).trim_start_matches("./").trim_start_matches('/').to_string();
        wanted.insert(repo.id.clone());
        files.push(PlanFile { repo_id: repo.id.clone(), path });
    }
    let checks: Vec<PlanCheck> =
        pairs("checks", "command")?.into_iter().map(|(repo, command)| PlanCheck { repo_id: repo.id.clone(), command, confirmed: false }).collect();
    let brief = args.get("brief").and_then(Value::as_str).map(str::trim).filter(|b| !b.is_empty()).map(str::to_string);
    let needs = args.get("needs_conversation").and_then(Value::as_bool).unwrap_or(false);
    update(app, id, |p| {
        if !wanted.is_empty() {
            p.repo_ids = project.repos.iter().filter(|r| wanted.contains(&r.id)).map(|r| r.id.clone()).collect();
        }
        if !files.is_empty() {
            p.files = files;
        }
        p.checks = checks;
        p.brief = brief;
        p.needs_conversation = needs;
    })?;
    Ok("Handed over. End your turn now with one short line; you can plan something else when the user asks.".into())
}

/// `plan_report`: the chat running a plan says whether the work is finished.
pub fn report<R: Runtime>(app: &AppHandle<R>, me: &Session, args: &Value) -> AppResult<String> {
    let id = me.plan_id.as_deref().ok_or_else(|| AppError::msg("This chat is not running a queued plan."))?;
    let done = match args.get("status").and_then(Value::as_str) {
        Some("done") => true,
        Some("blocked") => false,
        _ => return Err(AppError::msg("status must be done or blocked")),
    };
    let note = args.get("note").and_then(Value::as_str).map(str::trim).filter(|n| !n.is_empty()).map(str::to_string);
    update(app, id, |p| {
        p.reported_done = done;
        p.note = note;
    })?;
    Ok("Noted. End your turn now.".into())
}

/// The planning chat's turn is over: its plans can start.
pub fn handoff_over<R: Runtime>(app: &AppHandle<R>, session_id: &str) {
    let waiting: Vec<String> = app
        .state::<Store>()
        .read(|d| d.plans.iter().filter(|p| p.origin_session_id == session_id && !p.ready).map(|p| p.id.clone()).collect());
    for id in waiting {
        let _ = update(app, &id, |p| p.ready = true);
    }
}

// ---------------------------------------------------------------------------------------------
// Messages from the chat a plan belongs to

/// Reminds the chat that runs a plan how its work gets accepted.
const FOLLOW_UP_NOTE: &str = "[ClaudeStorm: the user wrote this about your plan. If you change files, call plan_report again when you finish; \
if it is only a question, just answer it.]";

/// Tells a plan something: one still in the queue gets it added to its text, any other gets it in
/// the chat that runs it. `from` is the planning chat when Claude passes it on; None is the user.
/// Returns what happened, for Claude.
pub async fn message<R: Runtime>(app: &AppHandle<R>, id: &str, text: String, attachments: Vec<String>, from: Option<&Session>) -> AppResult<String> {
    // Nothing starts meanwhile, so the plan is either in the queue or already has its chat.
    let _one = TICK.lock().await;
    let store = app.state::<Store>();
    let manager = app.state::<SessionManager>();
    let task = plan(&store, id)?;
    let delivered = match (task.status, task.session_id.as_deref()) {
        (PlanStatus::Cancelled, _) => return Err(AppError::msg(tr("That plan was cancelled; queue it again first.", "Ese plan se canceló; vuelve a encolarlo primero."))),
        (PlanStatus::Queued, _) => {
            let files = copy_attachments(&attachments_dir(&store.dir(), &task.origin_session_id), &attachments)?;
            let extra = with_attachment_list(text.trim().to_string(), &files);
            let current = self::text(&store, id)?;
            write_text(&store, id, &format!("{}\n\n## {}\n\n{extra}\n", current.trim_end(), tr("Added later", "Agregado después")))?;
            let project = store.project(&task.project_id)?;
            let repos: Vec<&Repo> = project.repos.iter().filter(|r| task.repo_ids.contains(&r.id)).collect();
            let named = files_in_text(&text, &repos);
            update(app, id, |p| {
                for file in named {
                    if !p.files.contains(&file) {
                        p.files.push(file);
                    }
                }
            })?;
            "Added to the plan, which is still in the queue."
        }
        (_, None) => return Err(AppError::msg(tr("That plan has no chat to write to.", "Ese plan no tiene un chat al que escribirle."))),
        (_, Some(session_id)) => {
            let reopened = task.status == PlanStatus::Done && task.place == Some(PlaceChoice::Main);
            if reopened && task.repo_ids.iter().any(|r| main_busy(&store, &manager, r, &task)) {
                return Err(AppError::msg(tr(
                    "The project folder is in use by other work. Wait for it to finish, or ask for a new plan.",
                    "Otro trabajo está usando la carpeta del proyecto. Espera a que termine o pide un plan nuevo.",
                )));
            }
            if reopened {
                // What it changes from now on is told apart from what others did since it finished.
                let project = store.project(&task.project_id)?;
                let repos: Vec<Repo> = project.repos.iter().filter(|r| task.repo_ids.contains(&r.id)).cloned().collect();
                let shots: HashMap<String, PlanSnapshot> = tauri::async_runtime::spawn_blocking(move || {
                    repos.iter().filter_map(|r| Some((r.id.clone(), PlanSnapshot { start: snapshot(Path::new(&r.path)).ok()?, end: None }))).collect()
                })
                .await
                .map_err(|e| AppError::msg(e.to_string()))?;
                update(app, id, |p| p.previous_snapshots = std::mem::replace(&mut p.snapshots, shots))?;
            }
            if store.session(session_id)?.archived {
                store.update_session(session_id, |s| s.archived = false)?;
            }
            let sent = match from {
                Some(chat) => manager.send_from_chat(app, chat, session_id, text.clone()),
                None => manager.send_noted(app, session_id, text.clone(), None, attachments, Some(FOLLOW_UP_NOTE)).map(|_| ChatDelivery::Started),
            };
            match sent {
                Ok(ChatDelivery::Started) => "Delivered: the plan's chat is starting on it.",
                Ok(ChatDelivery::Queued) => "Queued: the plan's chat gets it when its current turn ends.",
                Ok(ChatDelivery::Held) => "Held: that plan was stopped or failed, so it is not woken up. Tell the user to continue it.",
                Err(err) => {
                    if reopened {
                        let _ = update(app, id, |p| p.snapshots = std::mem::take(&mut p.previous_snapshots));
                    }
                    return Err(err);
                }
            }
        }
    };
    // The chat it belongs to keeps a trace, without using a turn of it.
    if from.is_none() {
        if let Ok(origin) = store.session(&task.origin_session_id) {
            let said = format!("{} «{}»: {}", tr("To", "Para"), task.title, text.trim().chars().take(400).collect::<String>());
            manager.record(app, &origin, vec![ChatItem::Notice { level: "info".into(), text: said }]);
        }
    }
    Ok(delivered.into())
}

/// `plans_list`: the plans a chat left in the queue and how they are going.
pub fn list_own(store: &Store, me: &Session) -> String {
    let plans: Vec<Value> = store.read(|d| {
        d.plans
            .iter()
            .filter(|p| p.origin_session_id == me.id)
            .map(|p| {
                let asking = d.sessions.iter().any(|s| p.session_id.as_ref() == Some(&s.id) && !s.approvals.is_empty());
                json!({
                    "id": p.id, "title": p.title, "status": p.status, "phase": p.phase, "waitingFor": p.waiting, "note": p.note,
                    "waitingForUser": asking, "chat": p.session_id, "finishedAt": p.finished_at,
                })
            })
            .collect()
    });
    json!({ "plans": plans }).to_string()
}

/// `plan_send`: the planning chat passes on what the user wants from one of its plans.
pub async fn send_own<R: Runtime>(app: &AppHandle<R>, me: &Session, args: &Value) -> AppResult<String> {
    let need = |key: &str| {
        let value = args.get(key).and_then(Value::as_str).map(str::trim).filter(|v| !v.is_empty());
        value.map(str::to_string).ok_or_else(|| AppError::msg(format!("{key} is required")))
    };
    let id = need("plan")?;
    let task = plan(&app.state::<Store>(), &id)?;
    if task.origin_session_id != me.id {
        return Err(AppError::msg("That plan is not one of this chat. Call plans_list."));
    }
    message(app, &id, need("message")?, Vec::new(), Some(me)).await
}

// ---------------------------------------------------------------------------------------------
// Turns of the chat that runs a plan

pub fn turn_started<R: Runtime>(app: &AppHandle<R>, session: &Session) {
    let Some(id) = &session.plan_id else { return };
    let Ok(current) = plan(&app.state::<Store>(), id) else { return };
    if !matches!(current.status, PlanStatus::Running | PlanStatus::NeedsYou | PlanStatus::Failed | PlanStatus::Review | PlanStatus::Done) {
        return;
    }
    let _ = update(app, id, |p| {
        // Picked up again by the user: it gets its own chances to fix what fails.
        if p.status != PlanStatus::Running {
            p.fix_attempts = 0;
        }
        if p.status != PlanStatus::Running || p.reported_done {
            p.resumed_from = Some(PlanResume { status: p.status, note: p.note.take(), finished_at: p.finished_at });
        }
        p.status = PlanStatus::Running;
        p.phase = None;
        p.reported_done = false;
        p.waiting = None;
        p.note = None;
        p.finished_at = None;
    });
}

/// The turn that just ended changed files: the plan needs a new verdict.
pub fn turn_edited<R: Runtime>(app: &AppHandle<R>, session_id: &str) {
    let found = app.state::<Store>().read(|d| d.plans.iter().find(|p| p.session_id.as_deref() == Some(session_id)).cloned());
    if let Some(p) = found.filter(|p| p.resumed_from.is_some() || !p.previous_snapshots.is_empty()) {
        let _ = update(app, &p.id, |p| {
            p.resumed_from = None;
            p.previous_snapshots.clear();
        });
    }
}

/// Leaves a plan as it was before a turn that changed nothing; false when it cannot be.
fn restore<R: Runtime>(app: &AppHandle<R>, task: &PlanTask, before: PlanResume) -> bool {
    let store = app.state::<Store>();
    if before.status == PlanStatus::Done {
        // Its work was merged, so the turn got a new worktree. Commands may have changed files there.
        let Some(session) = task.session_id.as_ref().and_then(|id| store.session(id).ok()) else { return false };
        if let Some(branch) = session.branch.clone() {
            let Ok(project) = store.project(&task.project_id) else { return false };
            let work: Vec<(PathBuf, PathBuf, String)> = project
                .repos
                .iter()
                .filter_map(|r| Some((PathBuf::from(&r.path), worktree_dir(&store.dir(), &session, &r.name), session.base_branches.get(&r.id)?.clone())))
                .collect();
            if !work.iter().all(|(_, dir, base)| worktree::is_pristine(dir, base)) {
                return false;
            }
            if work.iter().all(|(repo, dir, _)| worktree::remove(repo, dir, &branch, true).is_ok()) {
                if let Ok(updated) = store.update_session(&session.id, |s| {
                    s.branch = None;
                    s.base_branches.clear();
                }) {
                    emit_session(app, &updated);
                }
            }
        }
    }
    update(app, &task.id, |p| {
        p.status = before.status;
        p.note = before.note;
        p.finished_at = before.finished_at;
        p.resumed_from = None;
        if !p.previous_snapshots.is_empty() {
            p.snapshots = std::mem::take(&mut p.previous_snapshots);
        }
    })
    .is_ok()
}

fn start_checks<R: Runtime>(app: &AppHandle<R>, id: &str) {
    let _ = update(app, id, |p| {
        p.phase = Some(PlanPhase::Checking);
        p.reported_done = true;
        p.resumed_from = None;
        p.previous_snapshots.clear();
    });
    spawn_verify(app, id, false);
}

pub fn turn_ended<R: Runtime>(app: &AppHandle<R>, session_id: &str, outcome: Outcome) {
    let found = app.state::<Store>().read(|d| d.plans.iter().find(|p| p.session_id.as_deref() == Some(session_id)).cloned());
    let Some(current) = found.filter(|p| p.status == PlanStatus::Running) else { return };
    let needs_you = |note: String| {
        let _ = update(app, &current.id, |p| {
            p.status = PlanStatus::NeedsYou;
            p.note = Some(note);
        });
    };
    // A turn that neither edited nor reported anything leaves the plan as it was.
    if !matches!(outcome, Outcome::Failed(_)) && !current.reported_done && current.note.is_none() {
        match current.resumed_from.clone() {
            Some(before) if before.status == PlanStatus::Running && matches!(outcome, Outcome::Finished) => return start_checks(app, &current.id),
            Some(before) if before.status != PlanStatus::Running && restore(app, &current, before.clone()) => return,
            _ => {}
        }
    }
    match outcome {
        Outcome::Stopped => needs_you(tr("You stopped it.", "Lo detuviste.")),
        Outcome::Failed(error) => {
            let _ = update(app, &current.id, |p| {
                p.status = PlanStatus::Failed;
                p.note = Some(error.chars().take(600).collect());
                p.finished_at = Some(Utc::now());
            });
            if is_account_problem(&error) {
                // Every other plan would fail the same way.
                let _ = set_paused(app, &current.project_id, true);
            }
        }
        Outcome::Finished if current.reported_done => start_checks(app, &current.id),
        Outcome::Finished => needs_you(current.note.clone().unwrap_or_else(|| {
            tr("Claude ended its turn without saying the plan is finished.", "Claude terminó su turno sin decir que acabó el plan.")
        })),
    }
}

/// Errors every plan of the account would hit: login expired or usage limit reached.
fn is_account_problem(error: &str) -> bool {
    regex::Regex::new(r"(?i)failed to authenticate|not logged in|invalid api key|auth login|credit balance|rate.?limit|(usage|session|weekly|your) limit|limit reached")
        .expect("valid regex")
        .is_match(error)
}

// ---------------------------------------------------------------------------------------------
// Scheduler

/// Starts whatever can start now. Safe to call from anywhere: it works in the background.
pub fn tick<R: Runtime>(app: &AppHandle<R>) {
    if app.state::<Store>().read(|d| !d.plans.iter().any(|p| matches!(p.status, PlanStatus::Queued | PlanStatus::Running))) {
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let _one = TICK.lock().await;
        retry_merges(&app);
        let projects: HashSet<String> =
            app.state::<Store>().read(|d| d.plans.iter().filter(|p| p.status == PlanStatus::Queued).map(|p| p.project_id.clone()).collect());
        for project in projects {
            while start_next(&app, &project).await {}
        }
    });
}

/// Plans that passed their tests and were waiting for the main checkout.
fn retry_merges<R: Runtime>(app: &AppHandle<R>) {
    let store = app.state::<Store>();
    let waiting: Vec<PlanTask> = store.read(|d| {
        d.plans.iter().filter(|p| p.status == PlanStatus::Running && p.phase == Some(PlanPhase::Merging) && p.waiting.is_some()).cloned().collect()
    });
    let manager = app.state::<SessionManager>();
    for task in waiting.iter().filter(|p| !p.repo_ids.iter().any(|r| main_busy(&store, &manager, r, p))) {
        let _ = update(app, &task.id, |p| p.waiting = None);
        spawn_verify(app, &task.id, false);
    }
}

fn set_waiting<R: Runtime>(app: &AppHandle<R>, task: &PlanTask, why: String) {
    if task.waiting.as_deref() != Some(why.as_str()) {
        let _ = update(app, &task.id, |p| p.waiting = Some(why));
    }
}

/// Starts the first plan of a project that can run; false when none can.
async fn start_next<R: Runtime>(app: &AppHandle<R>, project_id: &str) -> bool {
    let store = app.state::<Store>();
    let manager = app.state::<SessionManager>();
    let Ok(project) = store.project(project_id) else { return false };
    let plans = queue_of(&store, project_id).plans;
    let editing = manager.editing(&store);
    let mine = store.read(|d| editing.iter().filter(|id| d.sessions.iter().any(|s| &s.id == *id && s.project_id == project_id)).count());
    let global = store.read(|d| d.settings.max_parallel_sessions.max(1));
    for task in plans.iter().filter(|p| p.status == PlanStatus::Queued && p.ready) {
        if project.queue_paused && !task.forced {
            continue;
        }
        if editing.len() >= global || (mine >= project.max_parallel.max(1) && !task.forced) {
            set_waiting(app, task, tr("Waiting for a free slot", "Espera un lugar libre"));
            continue;
        }
        if let Some(first) = task.after.as_ref().and_then(|id| plans.iter().find(|p| &p.id == id)).filter(|p| p.status != PlanStatus::Done) {
            set_waiting(app, task, format!("{} «{}»", tr("Goes after", "Va después de"), first.title));
            continue;
        }
        if !editing.is_empty() && !task.forced {
            let memory = tauri::async_runtime::spawn_blocking(free_memory_percent).await.ok().flatten();
            if memory.is_some_and(|free| free < MIN_FREE_MEMORY_PERCENT) {
                set_waiting(app, task, tr("Waiting for free memory", "Espera a que haya memoria libre"));
                continue;
            }
        }
        let overlaps = plans
            .iter()
            .find(|p| p.id != task.id && is_active(p) && p.files.iter().any(|f| task.files.contains(f)))
            .map(|p| p.title.clone());
        let repos: Vec<(Repo, bool)> = project
            .repos
            .iter()
            .filter(|r| task.repo_ids.contains(&r.id))
            .map(|r| (r.clone(), main_busy(&store, &manager, &r.id, task)))
            .collect();
        if repos.is_empty() {
            fail(app, task, tr("Its repos are no longer in the project.", "Sus repos ya no están en el proyecto."));
            continue;
        }
        let (files, dir) = (task.files.clone(), store.dir());
        let measured = tauri::async_runtime::spawn_blocking(move || {
            let facts: Vec<RepoFacts> = repos.iter().map(|(repo, busy)| repo_facts(repo, *busy, &files)).collect();
            (facts, free_disk(&dir))
        })
        .await;
        let Ok((facts, free)) = measured else { return false };
        match decide(task.place_choice, project.worktree_policy, &facts, overlaps.as_deref(), free) {
            Decision::Wait(why) => set_waiting(app, task, why),
            Decision::Start(place, why) => {
                // The user may have edited or cancelled it while its repos were measured.
                match plan(&store, &task.id) {
                    Ok(now) if now.status == PlanStatus::Queued => {
                        if let Err(err) = launch(app, &project, &now, place, why).await {
                            fail(app, task, err.to_string());
                        }
                    }
                    _ => {}
                }
                return true;
            }
        }
    }
    false
}

fn fail<R: Runtime>(app: &AppHandle<R>, task: &PlanTask, note: String) {
    let _ = update(app, &task.id, |p| {
        p.status = PlanStatus::Failed;
        p.waiting = None;
        p.note = Some(note);
        p.finished_at = Some(Utc::now());
    });
}

/// Creates the chat that runs a plan and sends it the plan.
async fn launch<R: Runtime>(app: &AppHandle<R>, project: &Project, task: &PlanTask, place: PlaceChoice, why: String) -> AppResult<()> {
    let store = app.state::<Store>();
    let origin = store.session(&task.origin_session_id).ok();
    let markdown = text(&store, &task.id)?;
    let repos: Vec<Repo> = project.repos.iter().filter(|r| task.repo_ids.contains(&r.id)).cloned().collect();
    let (bases, files, main) = (task.base_commits.clone(), task.files.clone(), place == PlaceChoice::Main);
    let (stale, snapshots) = tauri::async_runtime::spawn_blocking(move || {
        let stale: Vec<String> = repos.iter().filter_map(|r| changes_since(r, bases.get(&r.id)?, &files)).collect();
        let snapshots: HashMap<String, PlanSnapshot> = repos
            .iter()
            .filter(|_| main)
            .filter_map(|r| Some((r.id.clone(), PlanSnapshot { start: snapshot(Path::new(&r.path)).ok()?, end: None })))
            .collect();
        (stale, snapshots)
    })
    .await
    .map_err(|e| AppError::msg(e.to_string()))?;

    let inherit = match task.context_choice {
        ContextChoice::Conversation => true,
        ContextChoice::Clean => false,
        ContextChoice::Auto => task.needs_conversation,
    };
    let source = origin.as_ref().filter(|o| inherit && o.has_conversation && o.account_id == task.account_id).map(|o| o.claude_session_id.clone());
    let input = NewSession {
        title: task.title.clone(),
        description: None,
        repo_ids: task.repo_ids.clone(),
        model: task.model.clone(),
        permission_mode: Some(task.permission_mode.clone()),
        mode: if main { SessionMode::Direct } else { SessionMode::Isolated },
        account_id: task.account_id.clone(),
    };
    let created = create_session(app.clone(), app.state(), project.id.clone(), input).await?;
    let session = store.update_session(&created.id, |s| {
        s.plan_id = Some(task.id.clone());
        s.fork_from = source;
    })?;
    emit_session(app, &session);
    let started = update(app, &task.id, |p| {
        p.session_id = Some(session.id.clone());
        p.status = PlanStatus::Running;
        p.place = Some(place);
        p.place_reason = Some(why);
        p.snapshots = snapshots;
        p.waiting = None;
        p.note = None;
        p.started_at = Some(Utc::now());
    })?;
    let requests = origin.as_ref().map(|o| user_requests(&store, &o.id)).unwrap_or_default();
    let prompt = executor_prompt(project, &started, &markdown, origin.as_ref(), &requests, &stale);
    app.state::<SessionManager>().send_automatic(app, &session.id, tr("Run the queued plan (automatic)", "Ejecuta el plan encolado (automático)"), prompt)?;
    Ok(())
}

/// What the user wrote in the planning chat, most recent last.
fn user_requests(store: &Store, session_id: &str) -> Vec<String> {
    let items = History::new(&store.dir()).read(session_id).unwrap_or_default();
    let mut texts: Vec<String> = items
        .into_iter()
        .rev()
        .filter_map(|item| match item {
            ChatItem::Prompt { text, from: None, .. } => Some(text.chars().take(2000).collect()),
            _ => None,
        })
        .take(10)
        .collect();
    texts.reverse();
    texts
}

/// Commits made in a repo since the plan was approved, noting those that touch its files.
fn changes_since(repo: &Repo, base: &str, files: &[PlanFile]) -> Option<String> {
    let path = Path::new(&repo.path);
    let range = format!("{base}..HEAD");
    let log = run_git(path, &["log", "--oneline", "-n", "20", &range]).ok().filter(|l| !l.trim().is_empty())?;
    let changed = run_git(path, &["diff", "--name-only", base, "HEAD"]).unwrap_or_default();
    let touched: Vec<&str> = changed.lines().filter(|c| files.iter().any(|f| f.repo_id == repo.id && f.path == *c)).collect();
    let mut text = format!("{}:\n{}", repo.name, log.trim());
    if !touched.is_empty() {
        text.push_str(&format!("\nFiles of the plan that changed: {}", touched.join(", ")));
    }
    Some(text)
}

fn executor_prompt(project: &Project, task: &PlanTask, markdown: &str, origin: Option<&Session>, requests: &[String], stale: &[String]) -> String {
    let mut parts: Vec<String> = vec![
        "You are running a plan the user approved in another ClaudeStorm chat and left in the queue. Implement it completely. \
         The user may be away: decide small things yourself, and use AskUserQuestion only when you cannot continue without them."
            .into(),
        if task.place == Some(PlaceChoice::Worktree) {
            "You work in your own git worktree and branch. When you finish, ClaudeStorm commits, runs the tests and merges: do not merge or push.".into()
        } else {
            "You work in the user's main checkout, which may have changes that are not yours: leave them alone, and do not commit, stash or switch branches.".into()
        },
        "When everything in the plan is implemented and you have checked it as well as you can, call the ClaudeStorm tool plan_report with status \
         \"done\". If something prevents you from finishing, call it with status \"blocked\" and the reason. Nothing is tested or merged until you report \"done\"."
            .into(),
    ];
    let others: Vec<String> =
        project.repos.iter().filter(|r| !task.repo_ids.contains(&r.id)).map(|r| format!("- {}: {}", r.name, r.path)).collect();
    if !others.is_empty() {
        parts.push(format!("Other repos of the project, only to read:\n{}", others.join("\n")));
    }
    if !stale.is_empty() {
        parts.push(format!(
            "These commits arrived after the plan was approved. Check that the plan still fits before editing, and adapt it if needed:\n{}",
            stale.join("\n\n")
        ));
    }
    if let Some(brief) = &task.brief {
        parts.push(format!("Notes from the chat that made the plan:\n{brief}"));
    }
    if !requests.is_empty() {
        parts.push(format!("What the user wrote in that chat:\n<user_messages>\n{}\n</user_messages>", requests.join("\n---\n")));
    }
    if let Some(origin) = origin {
        parts.push(format!("If the plan leaves something unclear, read that chat with chat_read (chat id {}), or ask it with chat_send.", origin.id));
    }
    parts.push(format!("<approved_plan>\n{}\n</approved_plan>", markdown.trim()));
    parts.join("\n\n")
}

// ---------------------------------------------------------------------------------------------
// Git

fn head(repo: &Path) -> Option<String> {
    run_git(repo, &["rev-parse", "HEAD"]).ok().map(|s| s.trim().to_string())
}

/// Paths with uncommitted changes, relative to the repo's root.
fn dirty_paths(repo: &Path) -> Vec<String> {
    let out = run_git(repo, &["-c", "core.quotePath=false", "status", "--porcelain", "-uall", "--no-renames"]).unwrap_or_default();
    out.lines().filter_map(|l| l.get(3..)).map(|p| p.trim_matches('"').to_string()).collect()
}

/// Git tree with everything in a checkout, uncommitted and new files included, without touching
/// its index.
fn snapshot(repo: &Path) -> AppResult<String> {
    let index = repo.join(run_git(repo, &["rev-parse", "--git-path", "index"])?.trim());
    let temp = std::env::temp_dir().join(format!("claude-storm-index-{}", new_id()));
    if index.exists() {
        std::fs::copy(&index, &temp)?;
    }
    let git = |args: &[&str]| -> AppResult<String> {
        let out = crate::shell_env::command("git").arg("-C").arg(repo).args(args).env("GIT_INDEX_FILE", &temp).stdin(std::process::Stdio::null()).output()?;
        if !out.status.success() {
            return Err(AppError::msg(String::from_utf8_lossy(&out.stderr).trim().to_string()));
        }
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    };
    let tree = git(&["add", "-A"]).and_then(|_| git(&["write-tree"]));
    let _ = std::fs::remove_file(&temp);
    tree
}

/// Changes a plan made in a repo's main checkout, when they were recorded.
pub fn recorded_diff(store: &Store, session: &Session, repo_id: &str, repo: &Path) -> Option<AppResult<String>> {
    let task = plan(store, session.plan_id.as_deref()?).ok()?;
    let shot = task.snapshots.get(repo_id)?.clone();
    let end = match shot.end {
        Some(end) => end,
        None => match snapshot(repo) {
            Ok(tree) => tree,
            Err(err) => return Some(Err(err)),
        },
    };
    Some(run_git(repo, &["diff", "--no-color", &shot.start, &end]))
}

/// Schemas of the tools for planning and running chats.
pub fn tool_definitions() -> Vec<Value> {
    let repo = json!({ "type": "string", "description": "Repo name" });
    vec![
        json!({
            "name": "plan_handoff",
            "description": "Only right after the user queues your plan: gives the chat that will run it what it needs. ClaudeStorm uses the repos and files to decide where it works and what can run at the same time.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "plan": { "type": "string", "description": "Plan id given when it was queued" },
                    "repos": { "type": "array", "items": { "type": "string" }, "description": "Names of the only repos the plan changes" },
                    "files": {
                        "type": "array",
                        "description": "Files the plan changes or creates, with paths relative to their repo",
                        "items": { "type": "object", "properties": { "repo": repo.clone(), "path": { "type": "string" } }, "required": ["repo", "path"] }
                    },
                    "checks": {
                        "type": "array",
                        "description": "Commands that already exist in the repo and test this work, run from the repo's root and ending by themselves. Real tests, not just a build. Empty if there are none.",
                        "items": { "type": "object", "properties": { "repo": repo, "command": { "type": "string" } }, "required": ["repo", "command"] }
                    },
                    "brief": { "type": "string", "description": "What you learned that the plan does not say: decisions and their reasons, dead ends, traps in the code. Short." },
                    "needs_conversation": { "type": "boolean", "description": "true only if the plan and the brief are not enough and the whole conversation (costly) must be inherited" }
                },
                "required": ["plan", "repos", "files"]
            }
        }),
        json!({
            "name": "plans_list",
            "description": "The plans the user queued from this chat and how each one is going. To see what one is doing, use chat_read with its chat.",
            "inputSchema": { "type": "object", "properties": {} },
            "annotations": { "readOnlyHint": true }
        }),
        json!({
            "name": "plan_send",
            "description": "Passes on something the user wants from a plan queued from this chat: a change, an addition or a question. A plan still in the queue gets it added to its text; a finished one is reopened. Returns right away: do not wait or poll.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "plan": { "type": "string", "description": "Plan id from plans_list" },
                    "message": { "type": "string", "description": "Self-contained message, faithful to what the user asked" }
                },
                "required": ["plan", "message"]
            }
        }),
        json!({
            "name": "plan_report",
            "description": "Only in a chat running a queued plan: says the plan is finished, so it is tested and merged, or that you are blocked.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "status": { "type": "string", "enum": ["done", "blocked"] },
                    "note": { "type": "string", "description": "What is missing or what the user has to decide" }
                },
                "required": ["status"]
            }
        }),
    ]
}

#[cfg(test)]
mod tests;
