//! What the user does with a project's queue of approved plans.

use serde::Deserialize;
use tauri::{AppHandle, Manager, Runtime, State};

use crate::commands::projects::notify_projects_changed;
use crate::error::{AppError, AppResult};
use crate::i18n::tr;
use crate::models::{ContextChoice, PlaceChoice, PlanCheck, PlanPhase, PlanStatus, PlanTask, WorktreePolicy};
use crate::sessions::manager::{emit_session, SessionManager};
use crate::sessions::plans::{self, PlanQueue};
use crate::store::{find_project_mut, Store};

/// Editable fields of a queued plan; missing ones stay as they are.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PlanPatch {
    pub title: Option<String>,
    pub text: Option<String>,
    pub place_choice: Option<PlaceChoice>,
    pub context_choice: Option<ContextChoice>,
    pub model: Option<String>,
    pub permission_mode: Option<String>,
    /// Plan that must be done first; empty for none.
    pub after: Option<String>,
    pub checks: Option<Vec<PlanCheck>>,
}

#[derive(Debug, Clone, Copy, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub enum PlanAction {
    /// Run it now, ahead of the others and over the project's limit.
    Start,
    Cancel,
    /// Continue one that stopped, or queue it again when it never started.
    Retry,
    /// The user is satisfied with it as it is.
    Done,
    /// Merge it without tests: the user reviewed it.
    Integrate,
    /// Test it again (tests confirmed or fixed since).
    Verify,
    /// Take it off the list.
    Remove,
}

#[tauri::command]
pub fn list_plans(store: State<Store>, project_id: String) -> PlanQueue {
    plans::queue_of(&store, &project_id)
}

/// The Markdown of a plan.
#[tauri::command]
pub fn plan_text(store: State<Store>, plan_id: String) -> AppResult<String> {
    plans::text(&store, &plan_id)
}

#[tauri::command]
pub fn update_plan<R: Runtime>(app: AppHandle<R>, store: State<Store>, plan_id: String, patch: PlanPatch) -> AppResult<PlanTask> {
    let current = plans::plan(&store, &plan_id)?;
    // Tests can be confirmed at any moment; the rest only matters before it starts.
    let more = patch.title.is_some() || patch.text.is_some() || patch.place_choice.is_some() || patch.context_choice.is_some();
    if current.status != PlanStatus::Queued && (more || patch.model.is_some() || patch.permission_mode.is_some() || patch.after.is_some()) {
        return Err(AppError::msg("Only plans still in the queue can be edited."));
    }
    let after = patch.after.map(|id| Some(id).filter(|id| !id.is_empty()));
    if let Some(Some(first)) = &after {
        check_order(&store, &plan_id, first)?;
    }
    if let Some(text) = patch.text.as_ref().filter(|t| !t.trim().is_empty()) {
        plans::write_text(&store, &plan_id, text)?;
    }
    let updated = plans::update(&app, &plan_id, |p| {
        if let Some(title) = patch.title.map(|t| t.trim().chars().take(120).collect::<String>()).filter(|t| !t.is_empty()) {
            p.title = title;
        }
        if let Some(place) = patch.place_choice {
            p.place_choice = place;
        }
        if let Some(context) = patch.context_choice {
            p.context_choice = context;
        }
        if let Some(model) = patch.model {
            p.model = Some(model).filter(|m| !m.trim().is_empty());
        }
        if let Some(mode) = patch.permission_mode {
            p.permission_mode = mode;
        }
        if let Some(after) = after {
            p.after = after;
        }
        if let Some(checks) = patch.checks {
            p.checks = checks.into_iter().filter(|c| !c.command.trim().is_empty()).collect();
        }
    })?;
    plans::tick(&app);
    Ok(updated)
}

/// Refuses an order that would leave plans waiting for each other forever.
fn check_order(store: &Store, plan_id: &str, first: &str) -> AppResult<()> {
    let project = plans::plan(store, plan_id)?.project_id;
    let all = plans::queue_of(store, &project).plans;
    let mut next = Some(first.to_string());
    for _ in 0..=all.len() {
        let Some(id) = next else { return Ok(()) };
        if id == plan_id {
            break;
        }
        next = all.iter().find(|p| p.id == id).and_then(|p| p.after.clone());
    }
    Err(AppError::msg("Those plans would wait for each other."))
}

/// Puts the project's plans in the order of `plan_ids`; the ones not listed keep their place.
#[tauri::command]
pub fn reorder_plans<R: Runtime>(app: AppHandle<R>, store: State<Store>, project_id: String, plan_ids: Vec<String>) -> AppResult<()> {
    store.write(|d| {
        let listed = |p: &PlanTask| p.project_id == project_id && plan_ids.contains(&p.id);
        let mut moved: Vec<PlanTask> = d.plans.iter().filter(|p| listed(p)).cloned().collect();
        moved.sort_by_key(|p| plan_ids.iter().position(|id| id == &p.id));
        let mut moved = moved.into_iter();
        for slot in d.plans.iter_mut().filter(|p| listed(p)) {
            *slot = moved.next().expect("one plan per slot");
        }
        Ok(())
    })?;
    plans::emit(&app, &project_id);
    plans::tick(&app);
    Ok(())
}

/// Something the user asks a plan from the chat it belongs to.
#[tauri::command]
pub async fn send_to_plan<R: Runtime>(app: AppHandle<R>, plan_id: String, prompt: String, attachments: Vec<String>) -> AppResult<()> {
    plans::message(&app, &plan_id, prompt, attachments, None).await.map(|_| ())
}

#[tauri::command]
pub async fn plan_action<R: Runtime>(app: AppHandle<R>, plan_id: String, action: PlanAction) -> AppResult<()> {
    let store = app.state::<Store>();
    let manager = app.state::<SessionManager>();
    let task = plans::plan(&store, &plan_id)?;
    let session = task.session_id.as_ref().and_then(|id| store.session(id).ok());
    let refuse = || Err(AppError::msg("That cannot be done with this plan right now."));
    match action {
        PlanAction::Start => {
            if task.status != PlanStatus::Queued {
                return refuse();
            }
            plans::update(&app, &plan_id, |p| {
                p.forced = true;
                p.ready = true;
            })?;
        }
        PlanAction::Cancel => {
            if matches!(task.status, PlanStatus::Done | PlanStatus::Cancelled) {
                return refuse();
            }
            // First the plan, so its chat stopping does not ask for the user.
            plans::update(&app, &plan_id, |p| {
                p.status = PlanStatus::Cancelled;
                p.phase = None;
                p.waiting = None;
                p.note = None;
                p.finished_at = Some(chrono::Utc::now());
            })?;
            if let Some(session) = session {
                manager.stop(&app, &session.id).await?;
            }
        }
        PlanAction::Retry => {
            if !matches!(task.status, PlanStatus::NeedsYou | PlanStatus::Review | PlanStatus::Failed | PlanStatus::Cancelled) {
                return refuse();
            }
            match session.filter(|s| !s.archived) {
                Some(session) => {
                    plans::update(&app, &plan_id, |p| p.status = PlanStatus::NeedsYou)?;
                    let prompt = "Continue with the queued plan: check what is already done, finish the rest and call plan_report when everything is implemented.";
                    // A chat that failed before Claude read the plan has nothing to continue from.
                    let prompt = if session.has_conversation { prompt.to_string() } else { format!("{prompt}\n\n<approved_plan>\n{}\n</approved_plan>", plans::text(&store, &plan_id)?) };
                    manager.send_automatic(&app, &session.id, tr("Continue the plan (automatic)", "Continúa el plan (automático)"), prompt)?;
                }
                None => {
                    plans::update(&app, &plan_id, |p| {
                        p.status = PlanStatus::Queued;
                        p.session_id = None;
                        p.ready = true;
                        p.place = None;
                        p.place_reason = None;
                        p.note = None;
                        p.finished_at = None;
                    })?;
                }
            }
        }
        PlanAction::Done => {
            if !matches!(task.status, PlanStatus::NeedsYou | PlanStatus::Review | PlanStatus::Failed) {
                return refuse();
            }
            plans::update(&app, &plan_id, |p| {
                p.status = PlanStatus::Done;
                p.finished_at = Some(chrono::Utc::now());
            })?;
        }
        PlanAction::Integrate | PlanAction::Verify => {
            let idle = session.as_ref().is_some_and(|s| !manager.is_busy(s));
            let own_branch = session.as_ref().is_some_and(|s| s.branch.is_some());
            if !idle || !matches!(task.status, PlanStatus::NeedsYou | PlanStatus::Review) || (action == PlanAction::Integrate && !own_branch) {
                return refuse();
            }
            plans::update(&app, &plan_id, |p| {
                p.status = PlanStatus::Running;
                p.phase = Some(PlanPhase::Checking);
                p.fix_attempts = 0;
                p.note = None;
            })?;
            plans::spawn_verify(&app, &plan_id, action == PlanAction::Integrate);
        }
        PlanAction::Remove => {
            if matches!(task.status, PlanStatus::Running) {
                return refuse();
            }
            plans::remove(&app, &plan_id)?;
            // Without its plan, the chat that ran it would show up on its own in the list.
            if let Some(session) = session.filter(|s| !task.is_open() && !manager.is_busy(s)) {
                emit_session(&app, &store.update_session(&session.id, |s| s.archived = true)?);
            }
        }
    }
    manager.dequeue(&app);
    Ok(())
}

#[tauri::command]
pub fn set_queue_paused<R: Runtime>(app: AppHandle<R>, project_id: String, paused: bool) -> AppResult<()> {
    plans::set_paused(&app, &project_id, paused)
}

/// How many plans of a project may run at once and whether they may use worktrees.
#[tauri::command]
pub fn set_project_queue<R: Runtime>(
    app: AppHandle<R>,
    store: State<Store>,
    project_id: String,
    max_parallel: Option<usize>,
    worktree_policy: Option<WorktreePolicy>,
) -> AppResult<()> {
    store.write(|d| {
        let project = find_project_mut(d, &project_id)?;
        if let Some(max) = max_parallel {
            project.max_parallel = max.clamp(1, 10);
        }
        if let Some(policy) = worktree_policy {
            project.worktree_policy = policy;
        }
        Ok(())
    })?;
    notify_projects_changed(&app);
    plans::tick(&app);
    Ok(())
}
