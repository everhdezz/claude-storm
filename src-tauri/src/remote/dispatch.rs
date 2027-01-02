//! Runs a command a remote client asked for by calling the same functions the local windows
//! invoke, with the same camelCase arguments. Commands that only make sense on the client's own
//! machine (windows, editor, opening a browser) and the server-mode settings are not listed.

use base64::Engine;
use serde::Serialize;
use serde_json::Value;
use tauri::ipc::{Channel, InvokeResponseBody};
use tauri::{AppHandle, Manager};

use super::server::ConnCtx;
use super::ServerMsg;
use crate::commands as c;
use crate::error::AppResult;
use crate::store::Store;

/// Parses the arguments object into a struct with the listed fields.
macro_rules! args {
    ($v:expr; $($f:ident : $t:ty),* $(,)?) => {{
        #[derive(serde::Deserialize)]
        #[serde(rename_all = "camelCase")]
        #[allow(dead_code)]
        struct A { $($f: $t),* }
        serde_json::from_value::<A>($v).map_err(|e| format!("invalid arguments: {e}"))?
    }};
}

fn r<T: Serialize>(res: AppResult<T>) -> Result<Value, String> {
    match res {
        Ok(v) => serde_json::to_value(v).map_err(|e| e.to_string()),
        Err(e) => Err(e.to_string()),
    }
}

fn v<T: Serialize>(value: T) -> Result<Value, String> {
    serde_json::to_value(value).map_err(|e| e.to_string())
}

/// Commands that must run in arrival order (keystrokes and resizes of a terminal).
pub fn is_ordered(cmd: &str) -> bool {
    matches!(cmd, "terminal_write" | "terminal_resize")
}

/// Every command a remote client can call.
pub async fn call(app: &AppHandle, ctx: &ConnCtx, cmd: &str, args: Value) -> Result<Value, String> {
    #[cfg(debug_assertions)]
    eprintln!("[server] call {cmd}");
    let a = if args.is_null() { Value::Object(Default::default()) } else { args };
    let app = app.clone();
    let st = || app.state::<Store>();
    match cmd {
        // Projects
        "list_projects" => v(c::projects::list_projects(app.clone(), st())),
        "get_project" => { let x = args!(a; id: String); r(c::projects::get_project(st(), x.id)) }
        "create_project" => { let x = args!(a; name: String); r(c::projects::create_project(app.clone(), st(), x.name)) }
        "rename_project" => { let x = args!(a; id: String, name: String); r(c::projects::rename_project(app.clone(), st(), x.id, x.name)) }
        "delete_project" => { let x = args!(a; id: String); r(c::projects::delete_project(app.clone(), st(), x.id)) }
        "save_project_ui_state" => { let x = args!(a; id: String, state: Value); r(c::projects::save_project_ui_state(st(), x.id, x.state)) }

        // Repos
        "detect_repo" => { let x = args!(a; path: String); r(c::repos::detect_repo(x.path)) }
        "add_repos" => { let x = args!(a; project_id: String, paths: Vec<String>); r(c::repos::add_repos(app.clone(), st(), x.project_id, x.paths)) }
        "remove_repo" => { let x = args!(a; project_id: String, repo_id: String); r(c::repos::remove_repo(app.clone(), st(), x.project_id, x.repo_id)) }
        "update_repo" => { let x = args!(a; project_id: String, repo_id: String, patch: c::repos::RepoPatch); r(c::repos::update_repo(app.clone(), st(), x.project_id, x.repo_id, x.patch)) }
        "redetect_repo" => { let x = args!(a; project_id: String, repo_id: String); r(c::repos::redetect_repo(app.clone(), st(), x.project_id, x.repo_id)) }
        "refresh_repo_frameworks" => { let x = args!(a; project_id: String); r(c::repos::refresh_repo_frameworks(app.clone(), st(), x.project_id)) }
        "save_repo_layout" => { let x = args!(a; project_id: String, layout: Vec<crate::models::LayoutItem>); r(c::repos::save_repo_layout(app.clone(), st(), x.project_id, x.layout)) }

        // Files
        "repo_list_dir" => { let x = args!(a; project_id: String, repo_id: String, path: String); r(c::files::repo_list_dir(st(), x.project_id, x.repo_id, x.path)) }
        "repo_read_file" => { let x = args!(a; project_id: String, repo_id: String, path: String); r(c::files::repo_read_file(st(), x.project_id, x.repo_id, x.path)) }
        "repo_write_file" => { let x = args!(a; project_id: String, repo_id: String, path: String, content: String); r(c::files::repo_write_file(st(), x.project_id, x.repo_id, x.path, x.content)) }
        "search_file_names" => {
            let x = args!(a; project_id: String, repo_ids: Vec<String>, query: String);
            r(c::files::search_file_names(st(), app.state(), x.project_id, x.repo_ids, x.query).await)
        }
        "search_in_files" => {
            let x = args!(a; project_id: String, repo_ids: Vec<String>, query: String, case_sensitive: bool);
            r(c::files::search_in_files(st(), app.state(), x.project_id, x.repo_ids, x.query, x.case_sensitive).await)
        }

        // Git
        "git_status" => { let x = args!(a; path: String); r(c::git::git_status(x.path).await) }
        "git_init" => { let x = args!(a; path: String); r(c::git::git_init(x.path).await) }
        "git_branches" => { let x = args!(a; path: String); r(c::git::git_branches(x.path).await) }
        "git_checkout" => { let x = args!(a; path: String, name: String, remote: bool); r(c::git::git_checkout(x.path, x.name, x.remote).await) }
        "git_create_branch" => {
            let x = args!(a; path: String, name: String, start: Option<String>, checkout: bool);
            r(c::git::git_create_branch(x.path, x.name, x.start, x.checkout).await)
        }
        "git_rename_branch" => { let x = args!(a; path: String, from: String, to: String); r(c::git::git_rename_branch(x.path, x.from, x.to).await) }
        "git_delete_branch" => { let x = args!(a; path: String, name: String, force: bool); r(c::git::git_delete_branch(x.path, x.name, x.force).await) }
        "git_merge" => { let x = args!(a; path: String, name: String); r(c::git::git_merge(x.path, x.name).await) }
        "git_fetch" => { let x = args!(a; path: String); r(c::git::git_fetch(x.path).await) }
        "git_pull" => { let x = args!(a; path: String); r(c::git::git_pull(x.path).await) }

        // Settings (global settings of the server machine)
        "get_settings" => v(c::settings::get_settings(st())),
        "create_account" => { let x = args!(a; input: c::settings::NewAccount); r(c::settings::create_account(app.clone(), st(), x.input)) }
        "update_account" => { let x = args!(a; id: String, patch: c::settings::AccountPatch); r(c::settings::update_account(app.clone(), st(), x.id, x.patch)) }
        "delete_account" => { let x = args!(a; id: String); r(c::settings::delete_account(app.clone(), st(), x.id).await) }
        "set_model_enabled" => { let x = args!(a; id: String, enabled: bool); r(c::settings::set_model_enabled(app.clone(), st(), x.id, x.enabled)) }
        "set_default_model" => { let x = args!(a; id: Option<String>); r(c::settings::set_default_model(app.clone(), st(), x.id)) }
        "refresh_model_catalog" => { let x = args!(a; project_id: Option<String>); r(c::settings::refresh_model_catalog(app.clone(), st(), x.project_id).await) }
        "set_max_parallel_sessions" => { let x = args!(a; value: usize); r(c::settings::set_max_parallel_sessions(app.clone(), st(), x.value)) }
        "set_editor" => { let x = args!(a; editor: String); r(c::settings::set_editor(app.clone(), st(), x.editor)) }
        "set_notifications" => { let x = args!(a; mode: String); r(c::settings::set_notifications(app.clone(), st(), x.mode)) }
        "set_language" => { let x = args!(a; language: String); r(c::settings::set_language(app.clone(), st(), x.language)) }
        "set_project_account" => {
            let x = args!(a; project_id: String, account_id: Option<String>);
            r(c::settings::set_project_account(app.clone(), st(), x.project_id, x.account_id))
        }
        "set_project_color" => { let x = args!(a; project_id: String, color: Option<String>); r(c::settings::set_project_color(app.clone(), st(), x.project_id, x.color)) }

        // Processes (services)
        "start_command" => {
            let x = args!(a; project_id: String, repo_id: String, command_id: String, session_id: Option<String>);
            r(c::processes::start_command(app.clone(), st(), app.state(), x.project_id, x.repo_id, x.command_id, x.session_id).await)
        }
        "stop_process" => { let x = args!(a; process_id: String); r(c::processes::stop_process(app.clone(), app.state(), x.process_id).await) }
        "list_processes" => { let x = args!(a; project_id: String); v(c::processes::list_processes(app.state(), x.project_id)) }
        "process_logs" => { let x = args!(a; process_id: String); v(c::processes::process_logs(app.state(), x.process_id)) }
        "clear_process_logs" => { let x = args!(a; process_id: String); { c::processes::clear_process_logs(app.state(), x.process_id); v(()) } }
        "forget_process" => { let x = args!(a; process_id: String); { c::processes::forget_process(app.state(), x.process_id); v(()) } }
        "check_port" => { let x = args!(a; port: u16); v(c::processes::check_port(x.port).await) }

        // Terminals: output goes to this connection only, tagged with the client's stream id.
        "terminal_open" => {
            let x = args!(a; project_id: String, cwd: String, cols: u16, rows: u16, stream_id: String);
            let tx = ctx.tx.clone();
            let stream_id = x.stream_id;
            let channel = Channel::new(move |body| {
                if let InvokeResponseBody::Json(json) = body {
                    let payload: Value = serde_json::from_str(&json).unwrap_or(Value::Null);
                    let msg = ServerMsg::Stream { stream_id: stream_id.clone(), payload };
                    if let Ok(text) = serde_json::to_string(&msg) {
                        tx.send(tokio_tungstenite::tungstenite::Message::Text(text)).map_err(|_| tauri::Error::FailedToReceiveMessage)?;
                    }
                }
                Ok(())
            });
            let info = c::terminals::terminal_open(app.state(), x.project_id, x.cwd, x.cols, x.rows, channel).map_err(|e| e.to_string())?;
            ctx.terminals.lock().unwrap().push(info.id.clone());
            v(info)
        }
        "terminal_write" => { let x = args!(a; id: String, data: String); r(c::terminals::terminal_write(app.state(), x.id, x.data)) }
        "terminal_resize" => { let x = args!(a; id: String, cols: u16, rows: u16); r(c::terminals::terminal_resize(app.state(), x.id, x.cols, x.rows)) }
        "terminal_close" => {
            let x = args!(a; id: String);
            ctx.terminals.lock().unwrap().retain(|t| *t != x.id);
            c::terminals::terminal_close(app.state(), x.id);
            v(())
        }

        // Usage
        "claude_usage" => { let x = args!(a; project_id: String, force: bool); r(c::usage::claude_usage(app.clone(), st(), app.state(), x.project_id, x.force).await) }
        "claude_usage_cached" => { let x = args!(a; project_id: String); r(c::usage::claude_usage_cached(st(), app.state(), x.project_id)) }
        "account_usage" => { let x = args!(a; account_id: String, force: bool); r(c::usage::account_usage(app.clone(), st(), app.state(), x.account_id, x.force).await) }

        // Claude accounts living on the server (the login URL is opened by the client)
        "create_profile_account" => { let x = args!(a; input: c::profiles::NewProfile); r(c::profiles::create_profile_account(app.clone(), st(), x.input)) }
        "prepare_profile" => { let x = args!(a; account_id: String); r(c::profiles::prepare_profile(st(), x.account_id).await) }
        "start_profile_login" => { let x = args!(a; account_id: String); r(c::profiles::start_profile_login(app.clone(), st(), app.state(), x.account_id)) }
        "submit_login_code" => { let x = args!(a; login_id: String, code: String); r(c::profiles::submit_login_code(app.state(), x.login_id, x.code)) }
        "cancel_profile_login" => {
            let x = args!(a; login_id: Option<String>, account_id: String, discard: bool);
            r(c::profiles::cancel_profile_login(app.clone(), st(), app.state(), x.login_id, x.account_id, x.discard).await)
        }
        "verify_profile" => { let x = args!(a; account_id: String); r(c::profiles::verify_profile(app.clone(), st(), x.account_id).await) }
        "profile_status" => { let x = args!(a; account_id: String); r(c::profiles::profile_status(app.clone(), st(), x.account_id).await) }
        "resync_profile" => { let x = args!(a; account_id: String); r(c::profiles::resync_profile(st(), x.account_id).await) }

        // Sessions
        "list_sessions" => { let x = args!(a; project_id: String); v(c::sessions::list_sessions(st(), x.project_id)) }
        "create_session" => { let x = args!(a; project_id: String, input: c::sessions::NewSession); r(c::sessions::create_session(app.clone(), st(), x.project_id, x.input).await) }
        "session_history" => { let x = args!(a; session_id: String); r(c::sessions::session_history(st(), x.session_id)) }
        "send_session_prompt" => {
            let x = args!(a; session_id: String, prompt: String, model: Option<String>, attachments: Option<Vec<String>>);
            r(c::sessions::send_session_prompt(app.clone(), app.state(), x.session_id, x.prompt, x.model, x.attachments).await)
        }
        "stop_session" => { let x = args!(a; session_id: String); r(c::sessions::stop_session(app.clone(), app.state(), x.session_id).await) }
        "update_session" => { let x = args!(a; session_id: String, patch: c::sessions::SessionPatch); r(c::sessions::update_session(app.clone(), st(), x.session_id, x.patch)) }
        "duplicate_session" => { let x = args!(a; session_id: String); r(c::sessions::duplicate_session(app.clone(), st(), x.session_id)) }
        "archive_session" => {
            let x = args!(a; session_id: String, archived: bool, cleanup: Option<c::sessions::WorktreeCleanup>);
            r(c::sessions::archive_session(app.clone(), st(), app.state(), x.session_id, x.archived, x.cleanup).await)
        }
        "archive_idle_sessions" => { let x = args!(a; project_id: String); r(c::sessions::archive_idle_sessions(app.clone(), st(), app.state(), x.project_id).await) }
        "delete_session" => {
            let x = args!(a; session_id: String, cleanup: Option<c::sessions::WorktreeCleanup>);
            r(c::sessions::delete_session(app.clone(), st(), app.state(), x.session_id, x.cleanup).await)
        }
        "session_diff" => { let x = args!(a; session_id: String); r(c::sessions::session_diff(st(), x.session_id).await) }
        "session_folders" => { let x = args!(a; session_id: String); r(c::sessions::session_folders(st(), x.session_id)) }
        "session_send_now" => { let x = args!(a; session_id: String); r(c::sessions::session_send_now(app.clone(), app.state(), x.session_id).await) }
        "session_remove_pending" => {
            let x = args!(a; session_id: String, message_id: String);
            r(c::sessions::session_remove_pending(app.clone(), app.state(), x.session_id, x.message_id))
        }
        "session_answer_approval" => {
            let x = args!(a; session_id: String, approval_id: String, decision: crate::mcp::tools::ApprovalDecision);
            r(c::sessions::session_answer_approval(app.clone(), st(), app.state(), x.session_id, x.approval_id, x.decision))
        }
        "session_commit" => { let x = args!(a; session_id: String, message: String); r(c::sessions::session_commit(st(), x.session_id, x.message).await) }
        "list_plans" => { let x = args!(a; project_id: String); v(c::plans::list_plans(st(), x.project_id)) }
        "plan_text" => { let x = args!(a; plan_id: String); r(c::plans::plan_text(st(), x.plan_id)) }
        "update_plan" => { let x = args!(a; plan_id: String, patch: c::plans::PlanPatch); r(c::plans::update_plan(app.clone(), st(), x.plan_id, x.patch)) }
        "reorder_plans" => { let x = args!(a; project_id: String, plan_ids: Vec<String>); r(c::plans::reorder_plans(app.clone(), st(), x.project_id, x.plan_ids)) }
        "plan_action" => { let x = args!(a; plan_id: String, action: c::plans::PlanAction); r(c::plans::plan_action(app.clone(), x.plan_id, x.action).await) }
        "send_to_plan" => {
            let x = args!(a; plan_id: String, prompt: String, attachments: Vec<String>);
            r(c::plans::send_to_plan(app.clone(), x.plan_id, x.prompt, x.attachments).await)
        }
        "set_queue_paused" => { let x = args!(a; project_id: String, paused: bool); r(c::plans::set_queue_paused(app.clone(), x.project_id, x.paused)) }
        "set_project_queue" => {
            let x = args!(a; project_id: String, max_parallel: Option<usize>, worktree_policy: Option<crate::models::WorktreePolicy>);
            r(c::plans::set_project_queue(app.clone(), st(), x.project_id, x.max_parallel, x.worktree_policy))
        }
        "session_merge" => { let x = args!(a; session_id: String); r(c::sessions::session_merge(st(), x.session_id).await) }
        "session_remove_worktrees" => {
            let x = args!(a; session_id: String, delete_branch: bool);
            r(c::sessions::session_remove_worktrees(app.clone(), st(), x.session_id, x.delete_branch).await)
        }
        "attachment_path_of" => {
            let x = args!(a; path: Option<String>, session_id: Option<String>, name: Option<String>);
            r(c::sessions::attachment_path_of(st(), x.path, x.session_id, x.name))
        }
        // Binary payloads travel as base64.
        "attachment_bytes" => {
            let x = args!(a; path: Option<String>, session_id: Option<String>, name: Option<String>, download: Option<bool>);
            let bytes = c::sessions::attachment_bytes_confined(&st(), x.path, x.session_id, x.name, x.download.unwrap_or(false)).map_err(|e| e.to_string())?;
            v(base64::engine::general_purpose::STANDARD.encode(bytes))
        }
        "save_pasted_file" => {
            let x = args!(a; name: String, data: String);
            let bytes = base64::engine::general_purpose::STANDARD.decode(x.data.as_bytes()).map_err(|e| e.to_string())?;
            r(c::sessions::save_pasted_bytes(&st(), &x.name, &bytes))
        }

        // Keep awake
        "keep_awake_state" => v(c::keep_awake::keep_awake_state(app.state())),
        "set_keep_awake" => { let x = args!(a; on: bool); r(c::keep_awake::set_keep_awake(app.clone(), app.state(), x.on)) }

        // Wiki
        "wiki_tree" => { let x = args!(a; project_id: String); r(c::wiki::wiki_tree(app.clone(), x.project_id)) }
        "wiki_root" => { let x = args!(a; project_id: String); r(c::wiki::wiki_root(app.clone(), x.project_id)) }
        "wiki_read" => { let x = args!(a; project_id: String, path: String); r(c::wiki::wiki_read(app.clone(), x.project_id, x.path)) }
        "wiki_write" => { let x = args!(a; project_id: String, path: String, content: String); r(c::wiki::wiki_write(app.clone(), x.project_id, x.path, x.content)) }
        "wiki_create" => {
            let x = args!(a; project_id: String, parent: String, name: String, kind: c::wiki::WikiKind);
            r(c::wiki::wiki_create(app.clone(), x.project_id, x.parent, x.name, x.kind))
        }
        "wiki_rename" => { let x = args!(a; project_id: String, path: String, name: String); r(c::wiki::wiki_rename(app.clone(), x.project_id, x.path, x.name)) }
        "wiki_move" => { let x = args!(a; project_id: String, path: String, parent: String); r(c::wiki::wiki_move(app.clone(), x.project_id, x.path, x.parent)) }
        "wiki_delete" => { let x = args!(a; project_id: String, path: String); r(c::wiki::wiki_delete(app.clone(), x.project_id, x.path)) }

        // Only for remote clients
        "fs_list_dirs" => { let x = args!(a; path: Option<String>); r(c::remote::list_dirs(x.path)) }

        // The client keeps its own UI language; nothing to do on the server.
        "set_ui_locale" => Ok(Value::Null),
        _ => Err(format!("{cmd} is not available on a remote server")),
    }
}
