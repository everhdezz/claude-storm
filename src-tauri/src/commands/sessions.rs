use std::path::{Path, PathBuf};

use chrono::Utc;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, State};

use crate::error::{AppError, AppResult};
use crate::i18n::tr;
use crate::models::{new_id, PendingMessage, Project, Session, SessionMode, SessionStatus};
use crate::sessions::history::History;
use crate::sessions::manager::{emit_session, working_dir, SessionManager};
use crate::sessions::stream::ChatItem;
use crate::sessions::worktree;
use crate::store::Store;

/// Fields of the "new session" form.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewSession {
    pub title: String,
    pub description: Option<String>,
    pub repo_ids: Vec<String>,
    pub model: Option<String>,
    pub permission_mode: Option<String>,
    pub mode: SessionMode,
    /// Claude account of the chat; the project's when missing. It cannot change afterwards.
    #[serde(default)]
    pub account_id: Option<String>,
}

/// Editable fields of an existing session.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionPatch {
    pub title: Option<String>,
    pub description: Option<String>,
    pub model: Option<String>,
    pub permission_mode: Option<String>,
    /// Forget what the user allowed "always" in this session.
    #[serde(default)]
    pub clear_allowed_tools: bool,
}

/// What to do with an isolated session's worktrees when archiving or deleting it.
#[derive(Debug, Deserialize, Clone, Copy, PartialEq)]
#[serde(rename_all = "camelCase")]
pub enum WorktreeCleanup {
    Keep,
    RemoveWorktree,
    RemoveWorktreeAndBranch,
}

/// Diff of one repo of an isolated session.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RepoDiff {
    pub repo_id: String,
    pub repo_name: String,
    pub base: String,
    pub diff: String,
}

/// Folder a session works in for one repo.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionFolder {
    pub repo_id: String,
    pub repo_name: String,
    pub path: String,
    pub exists: bool,
}

/// Repos of the project included in a session, with their working folders.
fn session_repos(store: &Store, session: &Session, project: &Project) -> Vec<(String, String, PathBuf, PathBuf)> {
    session
        .repo_ids
        .iter()
        .filter_map(|id| project.repos.iter().find(|r| &r.id == id))
        .map(|r| {
            let wd = working_dir(&store.dir(), session, &r.id, &r.path, &r.name);
            (r.id.clone(), r.name.clone(), PathBuf::from(&r.path), wd)
        })
        .collect()
}

/// Keeps the repos that got a worktree (folders without git are worked on directly and have none).
fn with_worktree(session: &Session, repos: Vec<(String, String, PathBuf, PathBuf)>) -> Vec<(String, String, PathBuf, PathBuf)> {
    repos.into_iter().filter(|(id, ..)| session.base_branches.contains_key(id)).collect()
}

/// Lists the sessions of a project, newest activity first.
#[tauri::command]
pub fn list_sessions(store: State<Store>, project_id: String) -> Vec<Session> {
    let mut list: Vec<Session> = store.read(|d| d.sessions.iter().filter(|s| s.project_id == project_id).cloned().collect());
    // Chats from before accounts were per chat keep the account they were last used with.
    for session in list.iter_mut().filter(|s| s.account_id.is_none()) {
        if let Ok(pinned) = crate::sessions::manager::pin_account(&store, session) {
            *session = pinned;
        }
    }
    list.sort_by(|a, b| b.last_activity_at.cmp(&a.last_activity_at));
    list
}

/// Creates a session; isolated sessions get one worktree + branch per repo.
#[tauri::command]
pub async fn create_session<R: tauri::Runtime>(app: AppHandle<R>, store: State<'_, Store>, project_id: String, input: NewSession) -> AppResult<Session> {
    let project = store.project(&project_id)?;
    let title = input.title.trim().chars().take(120).collect::<String>();
    if title.is_empty() {
        return Err(AppError::msg("Session title cannot be empty"));
    }
    let account_id = match input.account_id.filter(|id| !id.trim().is_empty()) {
        Some(id) if store.read(|d| d.accounts.iter().any(|a| a.id == id)) => id,
        Some(_) => return Err(AppError::msg("That Claude account no longer exists. Pick another one.")),
        None => crate::sessions::manager::project_account(&store, &project_id)?.id,
    };
    let repo_ids: Vec<String> = input.repo_ids.into_iter().filter(|id| project.repos.iter().any(|r| &r.id == id)).collect();
    let now = Utc::now();
    let id = new_id();
    // Without repos the session chats from its own scratch folder; repos can be attached later (MCP).
    let workspace = repo_ids.is_empty().then(|| {
        let dir = crate::sessions::manager::workspace_dir(&store.dir(), &project_id, &id);
        dir.to_string_lossy().to_string()
    });
    if let Some(dir) = &workspace {
        std::fs::create_dir_all(dir)?;
    }
    // Nothing to isolate yet: worktrees only exist for repos picked at creation.
    let mode = if workspace.is_some() { SessionMode::Direct } else { input.mode };
    let mut session = Session {
        id: id.clone(),
        project_id: project_id.clone(),
        title: title.clone(),
        description: input.description.filter(|d| !d.trim().is_empty()),
        profile_id: None,
        account_id: Some(account_id),
        model: input.model.filter(|m| !m.trim().is_empty()),
        permission_mode: input.permission_mode.unwrap_or_else(|| "acceptEdits".into()),
        repo_ids,
        mode,
        branch: None,
        status: SessionStatus::Idle,
        claude_session_id: uuid::Uuid::new_v4().to_string(),
        has_conversation: false,
        created_at: now,
        last_activity_at: now,
        summary: None,
        files_touched: Vec::new(),
        archived: false,
        last_error: None,
        base_branches: Default::default(),
        last_model: None,
        pending: Vec::new(),
        approvals: Vec::new(),
        allowed_tools: Vec::new(),
        workspace,
        input_tokens: 0,
        output_tokens: 0,
        background_tasks: Vec::new(),
        implement_next: false,
        plan_id: None,
        fork_from: None,
    };

    // The worktrees wait for the first turn that may edit (see SessionManager::start), so chats that
    // only plan or ask never get one. Unless Claude Code could not resume the conversation there.
    if session.mode == SessionMode::Isolated && !can_defer_worktree(&store.dir(), &project, &session) {
        let (app_data, project, snapshot) = (store.dir(), project.clone(), session.clone());
        let made = tauri::async_runtime::spawn_blocking(move || worktree::create_for_session(&app_data, &project, &snapshot))
            .await
            .map_err(|e| AppError::msg(e.to_string()))??;
        if !made.notes.is_empty() {
            let text = format!("{}\n{}", tr("Worktree ready.", "Worktree preparado."), made.notes.join("\n"));
            let _ = History::new(&store.dir()).append(&id, &[ChatItem::Notice { level: "info".into(), text }]);
        }
        session.branch = Some(made.branch);
        session.base_branches = made.base_branches;
    }

    let created = session.clone();
    store.write(|d| {
        d.sessions.push(session);
        Ok(())
    })?;
    emit_session(&app, &created);
    Ok(created)
}

/// Whether the session's worktrees can be created later, moving its Claude conversation along: the
/// worktree that becomes the cwd must map to a transcript folder name we can predict.
fn can_defer_worktree(app_data: &Path, project: &Project, session: &Session) -> bool {
    let Some(first) = session.repo_ids.first().and_then(|id| project.repos.iter().find(|r| &r.id == id)) else { return true };
    let app_data = std::fs::canonicalize(app_data).unwrap_or_else(|_| app_data.to_path_buf());
    let cwd = crate::sessions::manager::worktree_dir(&app_data, session, &first.name);
    crate::sessions::transcript::project_folder_name(&cwd).is_some()
}

/// Returns the stored conversation of a session.
#[tauri::command]
pub fn session_history(store: State<Store>, session_id: String) -> AppResult<Vec<ChatItem>> {
    History::new(&store.dir()).read(&session_id)
}

/// Sends a prompt to a session (resuming its Claude conversation).
#[tauri::command]
pub async fn send_session_prompt<R: tauri::Runtime>(
    app: AppHandle<R>,
    manager: State<'_, SessionManager>,
    session_id: String,
    prompt: String,
    model: Option<String>,
    attachments: Option<Vec<String>>,
) -> AppResult<Session> {
    let attachments = attachments.unwrap_or_default();
    if prompt.trim().is_empty() && attachments.is_empty() {
        return Err(AppError::msg("Prompt is empty"));
    }
    let prompt = if prompt.trim().is_empty() { "Revisa los archivos adjuntos.".to_string() } else { prompt };
    manager.send(&app, &session_id, prompt, model.filter(|m| !m.trim().is_empty()), attachments)
}

/// Stops a working or queued session.
#[tauri::command]
pub async fn stop_session<R: tauri::Runtime>(app: AppHandle<R>, manager: State<'_, SessionManager>, session_id: String) -> AppResult<()> {
    manager.stop(&app, &session_id).await
}

/// Edits title, description, model or permission mode, or forgets the "always allow" rules.
#[tauri::command]
pub fn update_session(app: AppHandle, store: State<Store>, session_id: String, patch: SessionPatch) -> AppResult<Session> {
    let updated = store.update_session(&session_id, |s| {
        if let Some(title) = patch.title.map(|t| t.trim().to_string()).filter(|t| !t.is_empty()) {
            s.title = title;
        }
        if let Some(description) = patch.description {
            s.description = Some(description).filter(|d| !d.trim().is_empty());
        }
        if let Some(model) = patch.model {
            s.model = Some(model).filter(|m| !m.trim().is_empty());
        }
        if let Some(mode) = patch.permission_mode {
            s.permission_mode = mode;
        }
        if patch.clear_allowed_tools {
            s.allowed_tools.clear();
        }
    })?;
    emit_session(&app, &updated);
    Ok(updated)
}

/// Copies a session (settings and history) into a new one that continues from a fork of the conversation.
#[tauri::command]
pub fn duplicate_session(app: AppHandle, store: State<Store>, session_id: String) -> AppResult<Session> {
    let source = store.session(&session_id)?;
    if source.mode == SessionMode::Isolated {
        return Err(AppError::msg("Isolated sessions cannot be duplicated; create a new one instead."));
    }
    let now = Utc::now();
    let copy = Session {
        id: new_id(),
        title: format!("{} (copia)", source.title),
        status: SessionStatus::Idle,
        claude_session_id: uuid::Uuid::new_v4().to_string(),
        has_conversation: false,
        created_at: now,
        last_activity_at: now,
        files_touched: Vec::new(),
        archived: false,
        last_error: None,
        last_model: None,
        pending: Vec::new(),
        approvals: Vec::new(),
        allowed_tools: Vec::new(),
        input_tokens: 0,
        output_tokens: 0,
        background_tasks: Vec::new(),
        implement_next: false,
        plan_id: None,
        fork_from: None,
        ..source.clone()
    };
    History::new(&store.dir()).copy(&source.id, &copy.id)?;
    History::new(&store.dir()).append(
        &copy.id,
        &[ChatItem::Notice { level: "info".into(), text: tr("Copy: the history is only visual; Claude starts a new conversation.", "Copia: el historial es visual; Claude empieza una conversación nueva.") }],
    )?;
    let created = copy.clone();
    store.write(|d| {
        d.sessions.push(copy);
        Ok(())
    })?;
    emit_session(&app, &created);
    Ok(created)
}

/// Archives or restores a session, optionally cleaning its worktrees.
#[tauri::command]
pub async fn archive_session(
    app: AppHandle,
    store: State<'_, Store>,
    manager: State<'_, SessionManager>,
    session_id: String,
    archived: bool,
    cleanup: Option<WorktreeCleanup>,
) -> AppResult<Session> {
    if archived {
        manager.stop(&app, &session_id).await?;
        cleanup_worktrees(&store, &session_id, cleanup.unwrap_or(WorktreeCleanup::Keep)).await?;
    }
    let updated = store.update_session(&session_id, |s| {
        s.archived = archived;
        if matches!(s.status, SessionStatus::Working | SessionStatus::Queued) {
            s.status = SessionStatus::Interrupted;
        }
    })?;
    emit_session(&app, &updated);
    follow_origin(&app, &store, &session_id, archived);
    Ok(updated)
}

/// The chats that ran a chat's finished plans are only reachable from it, so they are archived and
/// restored with it. Those of unfinished plans stay and show up on their own.
fn follow_origin(app: &AppHandle, store: &Store, origin: &str, archived: bool) {
    let runners: Vec<String> = store.read(|d| {
        d.plans.iter().filter(|p| p.origin_session_id == origin && (!archived || !p.is_open())).filter_map(|p| p.session_id.clone()).collect()
    });
    for id in runners {
        if store.session(&id).is_ok_and(|s| s.archived != archived && !matches!(s.status, SessionStatus::Working | SessionStatus::Queued)) {
            if let Ok(updated) = store.update_session(&id, |s| s.archived = archived) {
                emit_session(app, &updated);
            }
        }
    }
}

/// Archives every session of the project that is not running, queued or waiting for an answer, nor
/// has plans still to finish.
/// Worktrees without changes or commits of their own are removed with their branch (nothing is
/// lost); the others are kept. Returns how many sessions were archived.
#[tauri::command]
pub async fn archive_idle_sessions(app: AppHandle, store: State<'_, Store>, manager: State<'_, SessionManager>, project_id: String) -> AppResult<usize> {
    let project = store.project(&project_id)?;
    let idle: Vec<Session> = store.read(|d| {
        d.sessions
            .iter()
            .filter(|s| s.project_id == project_id && !s.archived && s.approvals.is_empty())
            .filter(|s| !matches!(s.status, SessionStatus::Working | SessionStatus::Queued) && !manager.is_running(&s.id))
            .filter(|s| !crate::sessions::plans::holds_open_plan(d, &s.id))
            .cloned()
            .collect()
    });
    for session in &idle {
        let repos = with_worktree(session, session_repos(&store, session, &project));
        let mut removed = false;
        if session.mode == SessionMode::Isolated && !repos.is_empty() {
            let (branch, bases) = (session.branch.clone().unwrap_or_default(), session.base_branches.clone());
            removed = tauri::async_runtime::spawn_blocking(move || {
                let pristine = repos.iter().all(|(id, _, _, wt)| bases.get(id).is_some_and(|base| worktree::is_pristine(wt, base)));
                pristine && repos.iter().all(|(_, _, repo, wt)| worktree::remove(repo, wt, &branch, true).is_ok())
            })
            .await
            .unwrap_or(false);
        }
        if let Ok(updated) = store.update_session(&session.id, |s| {
            s.archived = true;
            // Back to "no worktree yet": if the chat is picked up again, its next editing turn makes a new one.
            if removed {
                s.branch = None;
                s.base_branches.clear();
            }
        }) {
            emit_session(&app, &updated);
        }
    }
    Ok(idle.len())
}

/// Deletes a session, its history and (optionally) its worktrees.
#[tauri::command]
pub async fn delete_session(
    app: AppHandle,
    store: State<'_, Store>,
    manager: State<'_, SessionManager>,
    session_id: String,
    cleanup: Option<WorktreeCleanup>,
) -> AppResult<()> {
    manager.stop(&app, &session_id).await?;
    cleanup_worktrees(&store, &session_id, cleanup.unwrap_or(WorktreeCleanup::RemoveWorktree)).await?;
    let session = store.session(&session_id)?;
    follow_origin(&app, &store, &session_id, true);
    store.write(|d| {
        d.sessions.retain(|s| s.id != session_id);
        // Without its chat a plan has nothing left to continue.
        for plan in d.plans.iter_mut().filter(|p| p.session_id.as_deref() == Some(session_id.as_str())) {
            plan.session_id = None;
            if plan.status != crate::models::PlanStatus::Done {
                plan.status = crate::models::PlanStatus::Cancelled;
            }
        }
        Ok(())
    })?;
    crate::sessions::plans::emit(&app, &session.project_id);
    History::new(&store.dir()).remove(&session_id);
    let _ = std::fs::remove_dir_all(store.dir().join("sessions").join(&session_id));
    crate::events::emit_project(
        &app,
        &session.project_id,
        "session-deleted",
        &serde_json::json!({ "projectId": session.project_id, "sessionId": session_id }),
    );
    Ok(())
}

/// Removes worktrees (and branches) of an isolated session according to the user's choice.
async fn cleanup_worktrees(store: &Store, session_id: &str, cleanup: WorktreeCleanup) -> AppResult<()> {
    let session = store.session(session_id)?;
    if session.mode != SessionMode::Isolated || cleanup == WorktreeCleanup::Keep {
        return Ok(());
    }
    let project = store.project(&session.project_id)?;
    let repos = with_worktree(&session, session_repos(store, &session, &project));
    let branch = session.branch.clone().unwrap_or_default();
    tauri::async_runtime::spawn_blocking(move || -> AppResult<()> {
        for (_, _, repo, wt) in repos {
            worktree::remove(&repo, &wt, &branch, cleanup == WorktreeCleanup::RemoveWorktreeAndBranch)?;
        }
        Ok(())
    })
    .await
    .map_err(|e| AppError::msg(e.to_string()))?
}

/// Sends the session's queued messages now, interrupting Claude's current turn if needed.
#[tauri::command]
pub async fn session_send_now(app: AppHandle, manager: State<'_, SessionManager>, session_id: String) -> AppResult<()> {
    manager.send_now(&app, &session_id).await
}

/// Removes a queued message; returns it so the UI can put it back in the composer.
#[tauri::command]
pub fn session_remove_pending(
    app: AppHandle,
    manager: State<SessionManager>,
    session_id: String,
    message_id: String,
) -> AppResult<Option<PendingMessage>> {
    manager.remove_pending(&app, &session_id, &message_id)
}

/// Answers a permission prompt or AskUserQuestion that Claude is waiting on.
#[tauri::command]
pub fn session_answer_approval<R: tauri::Runtime>(
    app: AppHandle<R>,
    store: State<Store>,
    mcp: State<crate::mcp::McpState>,
    session_id: String,
    approval_id: String,
    decision: crate::mcp::tools::ApprovalDecision,
) -> AppResult<()> {
    if mcp.answer(&approval_id, decision) {
        return Ok(());
    }
    // Nothing is waiting (Claude already stopped): just drop the stale card.
    let updated = store.update_session(&session_id, |s| s.approvals.retain(|a| a.id != approval_id))?;
    emit_session(&app, &updated);
    Err(AppError::msg("Claude is no longer waiting for this answer."))
}

/// Saves a file pasted from the clipboard (raw bytes; name in the `x-file-name` header) and
/// returns its path, so it can be attached like a picked or dropped file.
#[tauri::command]
pub fn save_pasted_file(store: State<Store>, request: tauri::ipc::Request) -> AppResult<String> {
    let tauri::ipc::InvokeBody::Raw(bytes) = request.body() else {
        return Err(AppError::msg("Expected the file's raw bytes"));
    };
    let raw_name = request.headers().get("x-file-name").and_then(|v| v.to_str().ok()).unwrap_or("pegado");
    save_pasted_bytes(&store, &percent_decode(raw_name), bytes)
}

/// Writes an uploaded or pasted file into its own folder under `pasted/` and returns its path.
pub fn save_pasted_bytes(store: &Store, raw_name: &str, bytes: &[u8]) -> AppResult<String> {
    let name = pasted_file_name(raw_name);
    let dir = store.dir().join("pasted").join(new_id());
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(name);
    std::fs::write(&path, bytes)?;
    Ok(path.to_string_lossy().to_string())
}

/// Largest attachment the viewer loads.
const MAX_PREVIEW_BYTES: u64 = 50 * 1024 * 1024;
/// Largest file that can be downloaded or shared into a chat. Remote clients get it whole as base64
/// (a third bigger), which must fit in one `remote::MAX_MESSAGE_BYTES` message.
pub const MAX_DOWNLOAD_BYTES: u64 = 100 * 1024 * 1024;

/// Where an attachment lives: a file picked in the composer (`path`), or one already sent, copied
/// into the chat's folder (`session_id` + `name`).
fn attachment_path(store: &Store, path: Option<String>, session_id: Option<String>, name: Option<String>) -> AppResult<PathBuf> {
    if let Some(path) = path.filter(|p| !p.trim().is_empty()) {
        // Paths Claude wrote in a reply: `~/…` from the home folder, relative ones from the chat's folder.
        if let Some(rest) = path.strip_prefix("~/") {
            return Ok(dirs::home_dir().ok_or_else(|| AppError::msg("No home folder"))?.join(rest));
        }
        let file = PathBuf::from(&path);
        if file.is_relative() {
            let session = store.session(session_id.as_deref().ok_or_else(|| AppError::msg("The file no longer exists."))?)?;
            let project = store.project(&session.project_id)?;
            let base = crate::sessions::manager::session_base_dir(&store.dir(), &session, &project).ok_or_else(|| AppError::msg("The file no longer exists."))?;
            return Ok(base.join(file));
        }
        return Ok(file);
    }
    let (Some(session_id), Some(name)) = (session_id, name) else {
        return Err(AppError::msg("Missing attachment"));
    };
    // Names come from the history: keep them inside the chat's attachments folder.
    let safe = pasted_file_name(&name);
    if safe != name || session_id.contains(['/', '\\', '.']) {
        return Err(AppError::msg("Invalid attachment name"));
    }
    Ok(crate::sessions::manager::attachments_dir(&store.dir(), &session_id).join(safe))
}

/// Full path of an attachment (to show it in Finder).
#[tauri::command]
pub fn attachment_path_of(store: State<Store>, path: Option<String>, session_id: Option<String>, name: Option<String>) -> AppResult<String> {
    Ok(attachment_path(&store, path, session_id, name)?.to_string_lossy().to_string())
}

/// Raw bytes of an attachment, for the viewer.
#[tauri::command]
pub fn attachment_bytes(
    store: State<Store>,
    path: Option<String>,
    session_id: Option<String>,
    name: Option<String>,
    download: Option<bool>,
) -> AppResult<tauri::ipc::Response> {
    let file = attachment_path(&store, path, session_id, name)?;
    Ok(tauri::ipc::Response::new(read_attachment(&file, download.unwrap_or(false))?))
}

/// Same as `attachment_bytes` for a remote client: a free `path` must be inside this app's own
/// folder (pasted or uploaded files, chat attachments) or one of the chat's working folders, never
/// anywhere else on the disk.
pub fn attachment_bytes_confined(store: &Store, path: Option<String>, session_id: Option<String>, name: Option<String>, download: bool) -> AppResult<Vec<u8>> {
    let file = attachment_path(store, path, session_id.clone(), name)?;
    let mut roots = vec![store.dir()];
    if let Some(session) = session_id.and_then(|id| store.session(&id).ok()) {
        if let Ok(project) = store.project(&session.project_id) {
            roots.extend(crate::sessions::manager::session_dirs(&store.dir(), &session, &project));
        }
    }
    let real = file.canonicalize().map_err(|_| AppError::msg("The file no longer exists."))?;
    if !roots.iter().filter_map(|r| r.canonicalize().ok()).any(|root| real.starts_with(root)) {
        return Err(AppError::msg("This file cannot be read remotely."));
    }
    read_attachment(&real, download)
}

/// Reads a file to preview it, or (`download`) to save a copy, which allows larger files.
fn read_attachment(file: &std::path::Path, download: bool) -> AppResult<Vec<u8>> {
    let meta = std::fs::metadata(&file).map_err(|_| AppError::msg("The file no longer exists."))?;
    if !meta.is_file() {
        return Err(AppError::msg("It is not a file."));
    }
    if download && meta.len() > MAX_DOWNLOAD_BYTES {
        return Err(AppError::msg("The file is too large to download (100 MB max)."));
    }
    if !download && meta.len() > MAX_PREVIEW_BYTES {
        return Err(AppError::msg("The file is too large to preview."));
    }
    Ok(std::fs::read(file)?)
}

/// Saves a downloaded file on this machine, at the path the user picked in the save dialog. Never
/// reachable from remote clients (it is not in `remote::dispatch`).
#[tauri::command]
pub fn save_download(request: tauri::ipc::Request) -> AppResult<()> {
    let tauri::ipc::InvokeBody::Raw(bytes) = request.body() else {
        return Err(AppError::msg("Expected the file's raw bytes"));
    };
    let path = request.headers().get("x-path").and_then(|v| v.to_str().ok()).map(percent_decode).unwrap_or_default();
    if path.trim().is_empty() || !std::path::Path::new(&path).is_absolute() {
        return Err(AppError::msg("Missing destination"));
    }
    Ok(std::fs::write(&path, bytes)?)
}

/// Copies a file Claude made into the chat's attachments, where the user (also from another
/// machine) can view and download it. Returns the name it got there and its size.
pub fn share_into_chat(store: &Store, session_id: &str, file: &std::path::Path, name: Option<&str>) -> AppResult<(String, u64)> {
    let meta = std::fs::metadata(file).map_err(|_| AppError::msg(format!("{} does not exist.", file.display())))?;
    if !meta.is_file() {
        return Err(AppError::msg("Only files can be shared; zip a folder first."));
    }
    if meta.len() > MAX_DOWNLOAD_BYTES {
        return Err(AppError::msg("The file is larger than 100 MB."));
    }
    let wanted = pasted_file_name(name.filter(|n| !n.trim().is_empty()).unwrap_or(&file.to_string_lossy()));
    let dir = crate::sessions::manager::attachments_dir(&store.dir(), session_id);
    std::fs::create_dir_all(&dir)?;
    let (stem, ext) = match wanted.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => (stem.to_string(), format!(".{ext}")),
        _ => (wanted.clone(), String::new()),
    };
    let mut target = wanted.clone();
    let mut n = 2;
    while dir.join(&target).exists() {
        // The same file shared again keeps its name.
        if std::fs::canonicalize(dir.join(&target)).ok() == std::fs::canonicalize(file).ok() {
            return Ok((target, meta.len()));
        }
        target = format!("{stem}-{n}{ext}");
        n += 1;
    }
    std::fs::copy(file, dir.join(&target))?;
    Ok((target, meta.len()))
}

/// Keeps only the file name part, without separators, so it cannot escape the target folder.
fn pasted_file_name(raw: &str) -> String {
    let name = raw.rsplit(['/', '\\']).next().unwrap_or_default().trim().trim_start_matches('.');
    if name.is_empty() { "pegado".into() } else { name.chars().take(120).collect() }
}

/// Decodes `encodeURIComponent` output (header values must be ASCII).
fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(b) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(b);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

/// Working folders of a session: its worktrees when isolated, the repos themselves otherwise.
#[tauri::command]
pub fn session_folders(store: State<Store>, session_id: String) -> AppResult<Vec<SessionFolder>> {
    let session = store.session(&session_id)?;
    let project = store.project(&session.project_id)?;
    Ok(session_repos(&store, &session, &project)
        .into_iter()
        .map(|(repo_id, repo_name, _, wd)| SessionFolder { repo_id, repo_name, exists: wd.exists(), path: wd.to_string_lossy().to_string() })
        .collect())
}

/// Diff of every repo of an isolated session against its base branch.
#[tauri::command]
pub async fn session_diff(store: State<'_, Store>, session_id: String) -> AppResult<Vec<RepoDiff>> {
    let session = store.session(&session_id)?;
    let project = store.project(&session.project_id)?;
    let repos = session_repos(&store, &session, &project);
    let bases = session.base_branches.clone();
    let isolated = session.mode == SessionMode::Isolated;
    // A queued plan shows what it changed, not everything uncommitted in the main checkout.
    let recorded: std::collections::HashMap<String, String> = {
        let app_store = &*store;
        repos
            .iter()
            .filter(|(id, ..)| !bases.contains_key(id))
            .filter_map(|(id, _, repo, _)| Some((id.clone(), crate::sessions::plans::recorded_diff(app_store, &session, id, repo)?.ok()?)))
            .collect()
    };
    tauri::async_runtime::spawn_blocking(move || {
        repos
            .into_iter()
            .filter(|(_, _, _, wd)| crate::git::is_repo(wd))
            .map(|(repo_id, repo_name, _, wd)| {
                if let Some(diff) = recorded.get(&repo_id) {
                    return Ok(RepoDiff { repo_id, repo_name, base: tr("before the plan", "antes del plan"), diff: diff.clone() });
                }
                let base = if isolated { bases.get(&repo_id).cloned().unwrap_or_else(|| "HEAD".into()) } else { "HEAD".into() };
                let diff = worktree::diff(&wd, &base)?;
                Ok(RepoDiff { repo_id, repo_name, base, diff })
            })
            .collect()
    })
    .await
    .map_err(|e| AppError::msg(e.to_string()))?
}

/// Commits all changes in an isolated session's worktrees.
#[tauri::command]
pub async fn session_commit(store: State<'_, Store>, session_id: String, message: String) -> AppResult<Vec<String>> {
    let (repos, _, _) = isolated_parts(&store, &session_id)?;
    let message = if message.trim().is_empty() { "ClaudeStorm session changes".to_string() } else { message };
    tauri::async_runtime::spawn_blocking(move || {
        let mut committed = Vec::new();
        for (_, name, _, wt) in repos {
            if worktree::commit(&wt, &message)? {
                committed.push(name);
            }
        }
        Ok(committed)
    })
    .await
    .map_err(|e| AppError::msg(e.to_string()))?
}

/// Merges an isolated session's branch into each repo's base branch.
#[tauri::command]
pub async fn session_merge(store: State<'_, Store>, session_id: String) -> AppResult<Vec<String>> {
    let (repos, branch, bases) = isolated_parts(&store, &session_id)?;
    tauri::async_runtime::spawn_blocking(move || {
        let mut merged = Vec::new();
        for (repo_id, name, repo, wt) in repos {
            if !run_porcelain(&wt)?.is_empty() {
                return Err(AppError::msg(format!("{name} has uncommitted changes in the session; commit them first.")));
            }
            let base = bases.get(&repo_id).cloned().unwrap_or_else(|| "main".into());
            worktree::merge(&repo, &base, &branch)?;
            merged.push(format!("{name} → {base}"));
        }
        Ok(merged)
    })
    .await
    .map_err(|e| AppError::msg(e.to_string()))?
}

/// Removes an isolated session's worktrees (keeping or deleting the branch).
#[tauri::command]
pub async fn session_remove_worktrees(app: AppHandle, store: State<'_, Store>, session_id: String, delete_branch: bool) -> AppResult<()> {
    let cleanup = if delete_branch { WorktreeCleanup::RemoveWorktreeAndBranch } else { WorktreeCleanup::RemoveWorktree };
    cleanup_worktrees(&store, &session_id, cleanup).await?;
    let updated = store.update_session(&session_id, |s| s.archived = true)?;
    emit_session(&app, &updated);
    Ok(())
}

/// Repos, branch and base branches of an isolated session.
#[allow(clippy::type_complexity)]
fn isolated_parts(
    store: &Store,
    session_id: &str,
) -> AppResult<(Vec<(String, String, PathBuf, PathBuf)>, String, std::collections::HashMap<String, String>)> {
    let session = store.session(session_id)?;
    if session.mode != SessionMode::Isolated {
        return Err(AppError::msg("Only isolated sessions have their own branch."));
    }
    let project = store.project(&session.project_id)?;
    Ok((with_worktree(&session, session_repos(store, &session, &project)), session.branch.clone().unwrap_or_default(), session.base_branches.clone()))
}

/// Porcelain status of a folder.
fn run_porcelain(dir: &Path) -> AppResult<String> {
    Ok(crate::git::run_git(dir, &["status", "--porcelain"])?.trim().to_string())
}

#[cfg(test)]
mod paste_tests {
    use super::*;

    #[test]
    fn sanitizes_pasted_names() {
        assert_eq!(pasted_file_name(&percent_decode("Captura%20de%20pantalla.png")), "Captura de pantalla.png");
        assert_eq!(pasted_file_name("../../etc/passwd"), "passwd");
        assert_eq!(pasted_file_name("..\\x.txt"), "x.txt");
        assert_eq!(pasted_file_name(".."), "pegado");
        assert_eq!(percent_decode("%C3%B1and%C3%BA"), "ñandú");
        assert_eq!(percent_decode("a%2"), "a%2");
    }

    #[test]
    fn shares_files_into_the_chat_attachments() {
        let root = std::env::temp_dir().join(format!("cs-share-{}", crate::models::new_id()));
        let store = Store::load(root.join("data")).unwrap();
        let file = root.join("out").join("map.png");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, b"png").unwrap();

        let (name, size) = share_into_chat(&store, "s1", &file, None).unwrap();
        assert_eq!((name.as_str(), size), ("map.png", 3));
        let dir = crate::sessions::manager::attachments_dir(&store.dir(), "s1");
        assert_eq!(std::fs::read(dir.join("map.png")).unwrap(), b"png");

        // Another file with the same name gets a suffix; folders and missing files are refused.
        std::fs::write(root.join("map.png"), b"other").unwrap();
        assert_eq!(share_into_chat(&store, "s1", &root.join("map.png"), None).unwrap().0, "map-2.png");
        assert!(share_into_chat(&store, "s1", &root.join("out"), None).is_err());
        assert!(share_into_chat(&store, "s1", &root.join("nope.txt"), None).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }
}
