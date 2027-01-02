//! What happens when a chat reports its plan finished: test the result and, when it worked in a
//! worktree, merge it into the main checkout. Whatever cannot be proved is left for the user.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use chrono::Utc;
use tauri::{AppHandle, Manager, Runtime};
use tokio::io::AsyncReadExt;

use super::place::main_busy;
use super::{dirty_paths, head, plan, snapshot, update};
use crate::error::{AppError, AppResult};
use crate::git::run_git;
use crate::i18n::tr;
use crate::models::{PlanPhase, PlanSnapshot, PlanStatus, PlanTask, Repo, RepoCommand};
use crate::proc_tree::{self, ProcessTree};
use crate::process_manager::{ProcessManager, ProcessStatus};
use crate::sessions::manager::{emit_session, worktree_dir, SessionManager};
use crate::sessions::worktree;
use crate::store::Store;

const CHECK_TIMEOUT: Duration = Duration::from_secs(20 * 60);
/// Characters of a failed test's output that Claude and the user get.
const CHECK_TAIL: usize = 4000;

/// Results are tested and merged one by one, so each one is tested on top of the previous.
static VERIFY: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Where a plan's result ends up after testing it.
#[derive(Debug, PartialEq)]
enum Verdict {
    Done(Option<String>),
    Review(String),
    NeedsYou(String),
    /// Ask its chat to fix something: what the user sees and what Claude gets.
    Fix(String, String),
    /// Tests passed; the main checkout is in use.
    WaitForMain,
    /// The chat started working again meanwhile: whatever it does next decides.
    Superseded,
}

/// Tests (unless the user already reviewed it, `by_user`) and merges a plan in the background.
pub fn spawn_verify<R: Runtime>(app: &AppHandle<R>, plan_id: &str, by_user: bool) {
    let (app, id) = (app.clone(), plan_id.to_string());
    tauri::async_runtime::spawn(async move {
        let _one = VERIFY.lock().await;
        let verdict = verify(&app, &id, by_user).await.unwrap_or_else(|err| Verdict::Review(err.to_string()));
        settle(&app, &id, verdict);
        app.state::<SessionManager>().dequeue(&app);
    });
}

fn settle<R: Runtime>(app: &AppHandle<R>, id: &str, verdict: Verdict) {
    let close = |status: PlanStatus, note: Option<String>| {
        // The user may have cancelled it meanwhile.
        let _ = update(app, id, |p| {
            if p.status == PlanStatus::Running {
                p.status = status;
                p.phase = None;
                p.waiting = None;
                p.note = note;
                p.finished_at = Some(Utc::now());
            }
        });
    };
    match verdict {
        Verdict::Superseded => {}
        Verdict::Done(note) => close(PlanStatus::Done, note),
        Verdict::Review(note) => close(PlanStatus::Review, Some(note)),
        Verdict::NeedsYou(note) => close(PlanStatus::NeedsYou, Some(note)),
        Verdict::WaitForMain => {
            let _ = update(app, id, |p| {
                p.phase = Some(PlanPhase::Merging);
                p.waiting = Some(tr("Ready to merge; waiting for the main folder", "Listo para integrar; espera la carpeta principal"));
            });
        }
        Verdict::Fix(text, prompt) => {
            if !is_current(app, id) {
                return;
            }
            let Ok(task) = update(app, id, |p| {
                p.phase = None;
                p.reported_done = false;
                p.resumed_from = None;
                p.fix_attempts += 1;
            }) else {
                return;
            };
            let Some(session) = task.session_id else { return };
            if let Err(err) = app.state::<SessionManager>().send_automatic(app, &session, text, prompt) {
                close(PlanStatus::Review, Some(err.to_string()));
            }
        }
    }
}

/// Still waiting for this verdict: nobody cancelled it and its chat did not start another turn.
fn is_current<R: Runtime>(app: &AppHandle<R>, id: &str) -> bool {
    let store = app.state::<Store>();
    let Ok(task) = plan(&store, id) else { return false };
    let idle = task.session_id.as_ref().and_then(|s| store.session(s).ok()).is_some_and(|s| !app.state::<SessionManager>().is_busy(&s));
    task.status == PlanStatus::Running && task.phase.is_some() && idle
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> AppResult<T> + Send + 'static) -> AppResult<T> {
    tauri::async_runtime::spawn_blocking(f).await.map_err(|e| AppError::msg(e.to_string()))?
}

/// A repo of the plan with its worktree.
#[derive(Clone)]
struct Work {
    repo: Repo,
    dir: PathBuf,
    base: String,
}

async fn verify<R: Runtime>(app: &AppHandle<R>, id: &str, by_user: bool) -> AppResult<Verdict> {
    if !is_current(app, id) {
        return Ok(Verdict::Superseded);
    }
    let store = app.state::<Store>();
    let task = plan(&store, id)?;
    let session = store.session(task.session_id.as_deref().unwrap_or_default())?;
    let project = store.project(&task.project_id)?;
    let repos: Vec<Repo> = project.repos.iter().filter(|r| task.repo_ids.contains(&r.id)).cloned().collect();
    if session.base_branches.is_empty() {
        return verify_main(app, &task, repos).await;
    }

    let work: Vec<Work> = repos
        .into_iter()
        .filter_map(|repo| {
            let base = session.base_branches.get(&repo.id)?.clone();
            Some(Work { dir: worktree_dir(&store.dir(), &session, &repo.name), base, repo })
        })
        .collect();
    if let Some(w) = work.iter().find(|w| w.base == "HEAD") {
        let why = tr("the main folder was not on a branch, so there is nowhere to merge", "la carpeta principal no estaba en una rama, no hay dónde integrar");
        return Ok(Verdict::Review(format!("{}: {why}", w.repo.name)));
    }

    // Its commits plus whatever reached the base branch meanwhile, tested together.
    let (title, items) = (task.title.clone(), work.clone());
    let (changed, conflicts) = blocking(move || commit_and_update(items, &title)).await?;
    if !conflicts.is_empty() {
        let list = conflicts.join("\n");
        if task.fix_attempts >= 2 {
            return Ok(Verdict::Review(format!("{}\n{list}", tr("It still has merge conflicts:", "Sigue con conflictos:"))));
        }
        return Ok(Verdict::Fix(
            tr("Solve the merge conflicts (automatic)", "Resuelve los conflictos (automático)"),
            format!(
                "The base branch changed while you worked and merging it into your branch left conflicts, already in your worktree:\n{list}\n\n\
                 Solve them keeping both intentions, remove every conflict marker and check the result. Do not abort the merge. Then call plan_report again."
            ),
        ));
    }
    if changed.is_empty() {
        return Ok(Verdict::Review(no_changes()));
    }

    if !by_user {
        let dirs: Vec<(Repo, PathBuf)> = changed.iter().map(|w| (w.repo.clone(), w.dir.clone())).collect();
        if let Some(verdict) = run_checks(&task, &dirs).await {
            // Its work is safe in its own branch: it does not hold anything back.
            return Ok(match verdict {
                Verdict::NeedsYou(note) => Verdict::Review(note),
                other => other,
            });
        }
    }
    if !is_current(app, id) {
        return Ok(Verdict::Superseded);
    }
    let manager = app.state::<SessionManager>();
    if changed.iter().any(|w| main_busy(&store, &manager, &w.repo.id, &task)) {
        return Ok(Verdict::WaitForMain);
    }
    let _ = update(app, id, |p| p.phase = Some(PlanPhase::Merging));
    let branch = session.branch.clone().unwrap_or_default();
    let (items, name) = (changed, branch.clone());
    let snapshots = match blocking(move || merge_all(&items, &name)).await? {
        Ok(snapshots) => snapshots,
        Err(note) => return Ok(Verdict::Review(note)),
    };
    let _ = update(app, id, |p| p.snapshots = snapshots);

    // Everything is in the base branch: free the disk its worktrees used.
    let processes = app.state::<ProcessManager>();
    for process in processes.list(&project.id) {
        if process.started_by.as_deref() == Some(session.id.as_str()) && process.status == ProcessStatus::Running {
            let _ = processes.stop(app, &process.id).await;
        }
    }
    let cleaned = blocking(move || work.iter().try_for_each(|w| worktree::remove(Path::new(&w.repo.path), &w.dir, &branch, true))).await;
    if let Err(err) = cleaned {
        return Ok(Verdict::Done(Some(format!("{} {err}", tr("Merged, but its worktree could not be deleted:", "Integrado, pero no se pudo borrar su worktree:")))));
    }
    if let Ok(updated) = store.update_session(&session.id, |s| {
        s.branch = None;
        s.base_branches.clear();
    }) {
        emit_session(app, &updated);
    }
    Ok(Verdict::Done(None))
}

fn no_changes() -> String {
    tr("Claude says it finished, but it changed no files.", "Claude dice que terminó, pero no cambió ningún archivo.")
}

/// Commits each worktree and brings its base branch in. Returns the ones with changes and the
/// conflicts found (left in the worktree for its chat to solve).
fn commit_and_update(items: Vec<Work>, title: &str) -> AppResult<(Vec<Work>, Vec<String>)> {
    let mut changed = Vec::new();
    let mut conflicts = Vec::new();
    for item in items {
        let marked = conflict_markers(&item.dir);
        if !marked.is_empty() {
            conflicts.push(format!("{}: {}", item.repo.name, marked.join(", ")));
            continue;
        }
        worktree::commit(&item.dir, title)?;
        if run_git(&item.dir, &["rev-list", "--count", &format!("{}..HEAD", item.base)])?.trim() == "0" {
            continue;
        }
        if let Err(err) = run_git(&item.dir, &["merge", "--no-edit", &item.base]) {
            let files = unmerged(&item.dir);
            if files.is_empty() {
                return Err(err);
            }
            conflicts.push(format!("{}: {}", item.repo.name, files.join(", ")));
            continue;
        }
        changed.push(item);
    }
    Ok((changed, conflicts))
}

fn unmerged(dir: &Path) -> Vec<String> {
    let out = run_git(dir, &["-c", "core.quotePath=false", "diff", "--name-only", "--diff-filter=U"]).unwrap_or_default();
    out.lines().map(str::to_string).collect()
}

/// Files of an unfinished merge that still have conflict markers.
fn conflict_markers(dir: &Path) -> Vec<String> {
    let marked = |file: &String| {
        std::fs::read(dir.join(file)).is_ok_and(|b| String::from_utf8_lossy(&b).lines().any(|l| l.starts_with("<<<<<<< ") || l.starts_with(">>>>>>> ")))
    };
    unmerged(dir).into_iter().filter(marked).collect()
}

/// Merges the branch into every repo's base, or into none and says why. The branch already contains
/// its base, so only the branch or the files the user has in the main checkout can be in the way.
fn merge_all(items: &[Work], branch: &str) -> AppResult<Result<HashMap<String, PlanSnapshot>, String>> {
    for item in items {
        let main = Path::new(&item.repo.path);
        let current = worktree::current_branch(main)?;
        if current != item.base {
            let (on, not) = (tr("the main folder is on", "la carpeta principal está en"), tr("not on", "no en"));
            return Ok(Err(format!("{}: {on} «{current}», {not} «{}»", item.repo.name, item.base)));
        }
        if run_git(main, &["merge-base", "--is-ancestor", &item.base, branch]).is_err() {
            let why = tr("its base branch changed during the tests; run them again", "su rama base cambió durante las pruebas; vuelve a correrlas");
            return Ok(Err(format!("{}: {why}", item.repo.name)));
        }
        let incoming = run_git(main, &["-c", "core.quotePath=false", "diff", "--name-only", &item.base, branch])?;
        let dirty = dirty_paths(main);
        let blocked: Vec<&str> = incoming.lines().filter(|f| dirty.iter().any(|d| d == f)).collect();
        if !blocked.is_empty() {
            let why = tr("the main folder has uncommitted changes in", "la carpeta principal tiene cambios sin commit en");
            return Ok(Err(format!("{}: {why} {}", item.repo.name, blocked.join(", "))));
        }
    }
    let mut snapshots: HashMap<String, PlanSnapshot> = HashMap::new();
    for item in items {
        let main = Path::new(&item.repo.path);
        let start = head(main).unwrap_or_default();
        if let Err(err) = worktree::merge(main, &item.base, branch) {
            let _ = run_git(main, &["merge", "--abort"]);
            let done: Vec<&str> = items.iter().filter(|i| snapshots.contains_key(&i.repo.id)).map(|i| i.repo.name.as_str()).collect();
            let already = if done.is_empty() { String::new() } else { format!(" ({}: {})", tr("already merged", "ya integrados"), done.join(", ")) };
            return Ok(Err(format!("{}: {err}{already}", item.repo.name)));
        }
        snapshots.insert(item.repo.id.clone(), PlanSnapshot { start, end: head(main) });
    }
    Ok(Ok(snapshots))
}

/// A plan that worked in the main checkout: its changes are already there, so they are only tested.
async fn verify_main<R: Runtime>(app: &AppHandle<R>, task: &PlanTask, repos: Vec<Repo>) -> AppResult<Verdict> {
    let (mut shots, items) = (task.snapshots.clone(), repos.clone());
    let shots = blocking(move || {
        for repo in &items {
            if let Some(shot) = shots.get_mut(&repo.id) {
                shot.end = snapshot(Path::new(&repo.path)).ok();
            }
        }
        Ok(shots)
    })
    .await?;
    let _ = update(app, &task.id, |p| p.snapshots = shots.clone());
    // Folders without git cannot tell, so they count as changed.
    let changed: Vec<(Repo, PathBuf)> = repos
        .into_iter()
        .filter(|r| shots.get(&r.id).is_none_or(|s| s.end.as_ref() != Some(&s.start)))
        .map(|r| (r.clone(), PathBuf::from(&r.path)))
        .collect();
    if changed.is_empty() {
        return Ok(Verdict::Review(no_changes()));
    }
    let verdict = run_checks(task, &changed).await;
    if !is_current(app, &task.id) {
        return Ok(Verdict::Superseded);
    }
    Ok(verdict.unwrap_or(Verdict::Done(None)))
}

/// Test commands of a repo for a plan: the ones the user confirmed and the repo's own.
pub(super) fn checks_for(task: &PlanTask, repo: &Repo) -> Vec<String> {
    let is_test = |c: &&RepoCommand| {
        let words = format!("{} {}", c.label, c.command).to_lowercase();
        let named = |w: &str| matches!(w, "test" | "tests" | "pytest" | "phpunit" | "pest" | "vitest" | "jest");
        !c.long_running && words.split(|ch: char| !ch.is_alphanumeric()).any(named)
    };
    let mut own: Vec<String> = repo.commands.iter().filter(is_test).map(|c| c.command.clone()).collect();
    if own.is_empty() {
        own.extend(crate::detect::test_command(Path::new(&repo.path), repo.package_manager.as_deref()));
    }
    let mut commands: Vec<String> = task.checks.iter().filter(|c| c.confirmed && c.repo_id == repo.id).map(|c| c.command.clone()).collect();
    for command in own {
        if !commands.contains(&command) {
            commands.push(command);
        }
    }
    commands
}

/// Runs the tests of every changed repo; None when all of them have tests and pass.
async fn run_checks(task: &PlanTask, repos: &[(Repo, PathBuf)]) -> Option<Verdict> {
    let mut untested = Vec::new();
    for (repo, dir) in repos {
        let commands = checks_for(task, repo);
        if commands.is_empty() {
            untested.push(repo.name.clone());
        }
        for command in commands {
            let Err(output) = run_check(dir, &command).await else { continue };
            if task.fix_attempts > 0 {
                return Some(Verdict::NeedsYou(format!("{} `{command}` ({}):\n{output}", tr("Tests keep failing:", "Las pruebas siguen fallando:"), repo.name)));
            }
            return Some(Verdict::Fix(
                tr("Fix the failing tests (automatic)", "Arregla las pruebas que fallan (automático)"),
                format!(
                    "ClaudeStorm ran `{command}` in {} to verify your work and it failed:\n\n```\n{output}\n```\n\n\
                     Fix the cause (do not weaken or skip tests to make them pass) and call plan_report again. If it also failed before your \
                     changes, or it cannot be fixed here, report \"blocked\" with the reason.",
                    repo.name
                ),
            ));
        }
    }
    if untested.is_empty() {
        return None;
    }
    let mut note = format!("{} {}.", tr("There are no tests for", "No hay pruebas para"), untested.join(", "));
    if task.checks.iter().any(|c| !c.confirmed) {
        note.push_str(&tr(" Claude proposed some: confirm them to use them.", " Claude propuso algunas: confírmalas para usarlas."));
    }
    Some(Verdict::Review(note))
}

/// Runs a test command; on failure returns the end of its output.
pub(super) async fn run_check(dir: &Path, command: &str) -> Result<(), String> {
    let (shell, args) = crate::shell_env::shell_invocation(&format!("({command}) 2>&1"));
    let mut cmd = crate::shell_env::async_command(&shell);
    // CI makes most test runners run once instead of watching.
    cmd.args(args).env("CI", "true").current_dir(dir);
    cmd.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null());
    proc_tree::isolate(&mut cmd);
    let mut child = cmd.spawn().map_err(|e| e.to_string())?;
    let tree = ProcessTree::attach(&child).map_err(|e| e.to_string())?;
    let mut stdout = child.stdout.take().expect("piped");
    let mut output: Vec<u8> = Vec::new();
    let finished = tokio::time::timeout(CHECK_TIMEOUT, async {
        let mut buf = [0u8; 8192];
        while let Ok(n) = stdout.read(&mut buf).await {
            if n == 0 {
                break;
            }
            output.extend_from_slice(&buf[..n]);
            if output.len() > CHECK_TAIL * 8 {
                output.drain(..output.len() - CHECK_TAIL * 4);
            }
        }
        child.wait().await
    })
    .await;
    // Nothing the tests left behind keeps running.
    tree.kill();
    let text = String::from_utf8_lossy(&output).to_string();
    let tail: String = text.chars().skip(text.chars().count().saturating_sub(CHECK_TAIL)).collect();
    match finished {
        Ok(Ok(status)) if status.success() => Ok(()),
        Ok(Ok(status)) => Err(format!("{}\n({status})", tail.trim())),
        Ok(Err(err)) => Err(err.to_string()),
        Err(_) => Err(format!("{}\n({})", tail.trim(), tr("stopped after 20 minutes", "detenido tras 20 minutos"))),
    }
}
