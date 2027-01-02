mod accounts;
mod commands;
mod detect;
mod error;
mod events;
mod git;
mod i18n;
mod keep_awake;
mod login;
mod mcp;
mod models;
mod proc_tree;
mod remote;
mod process_manager;
mod profiles;
mod pty;
mod search;
mod sessions;
mod shell_env;
mod store;
mod terminal;
mod usage;

use tauri::{Manager, RunEvent, WindowEvent};

use commands::projects::notify_projects_changed;
use commands::windows::{no_windows_left, project_id_from_label, show_welcome};
use process_manager::ProcessManager;
use sessions::manager::SessionManager;
use store::Store;
use login::LoginManager;
use terminal::TerminalManager;
use usage::service::UsageService;

/// Builds and runs the Tauri application.
pub fn run() {
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_notification::init())
        .manage(ProcessManager::default())
        .manage(TerminalManager::default())
        .manage(UsageService::default())
        .manage(SessionManager::default())
        .manage(keep_awake::KeepAwake::default())
        .manage(std::sync::Arc::new(search::FileLists::default()))
        .manage(LoginManager::default())
        .manage(mcp::McpState::default())
        .manage(mcp::control::ControlMcp::default())
        .manage(remote::server::Gateway::default())
        .manage(remote::client::RemoteHub::default())
        .setup(|app| {
            std::thread::spawn(|| {
                shell_env::login_env();
            });
            let dir = data_dir(app.path().app_data_dir()?);
            app.state::<UsageService>().load_from(&dir);
            app.manage(Store::load(dir)?);
            mcp::start(app.handle().clone());
            mcp::control::apply(app.handle());
            remote::server::apply(app.handle());
            app.state::<remote::client::RemoteHub>().start_all(app.handle());
            if server_mode(app.handle()) {
                let _ = commands::keep_awake::set_keep_awake(app.handle().clone(), app.state(), true);
            }
            if std::env::args().any(|a| a == "--background") {
                if let Some(welcome) = app.get_webview_window(commands::windows::WELCOME_LABEL) {
                    let _ = welcome.hide();
                }
            }
            let handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                let store = handle.state::<Store>();
                let stale = store.read(|d| d.settings.catalog_updated_at.is_none_or(|t| (chrono::Utc::now() - t).num_hours() >= 24));
                if stale {
                    if let Err(err) = commands::settings::refresh_catalog(&handle, &store, None).await {
                        eprintln!("model catalog refresh failed: {err}");
                    }
                }
            });
            #[cfg(debug_assertions)]
            if let Ok(id) = std::env::var("CLAUDE_STORM_OPEN_PROJECT") {
                let handle = app.handle().clone();
                let store = app.state::<Store>();
                if let Err(err) = commands::windows::open_project_window(handle, store, id) {
                    eprintln!("CLAUDE_STORM_OPEN_PROJECT failed: {err}");
                }
            }
            #[cfg(debug_assertions)]
            if let Some((server, project)) = std::env::var("CLAUDE_STORM_OPEN_REMOTE").ok().as_deref().and_then(|v| v.split_once(':')) {
                if let Err(err) = commands::remote::open_remote_project_window(app.handle().clone(), server.into(), project.into(), None) {
                    eprintln!("CLAUDE_STORM_OPEN_REMOTE failed: {err}");
                }
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::Destroyed = event {
                let remote = window.label().starts_with(remote::REMOTE_LABEL_PREFIX);
                if let Some(project_id) = project_id_from_label(window.label()) {
                    // In server mode (or with the control MCP on) the work keeps going for the remote
                    // clients and for when the window is opened again; otherwise closing the window ends it.
                    // Queued plans that are already running also finish.
                    let store = window.app_handle().state::<Store>();
                    if !keeps_running(window.app_handle()) && !sessions::plans::has_running(&store, project_id) {
                        window.app_handle().state::<ProcessManager>().stop_project(project_id);
                        window.app_handle().state::<TerminalManager>().close_project(project_id);
                        window.app_handle().state::<SessionManager>().stop_project(window.app_handle(), project_id);
                    }
                    notify_projects_changed(window.app_handle());
                }
                if (remote || project_id_from_label(window.label()).is_some()) && no_windows_left(window.app_handle()) {
                    let _ = show_welcome(window.app_handle());
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::projects::list_projects,
            commands::projects::get_project,
            commands::projects::create_project,
            commands::projects::rename_project,
            commands::projects::delete_project,
            commands::projects::save_project_ui_state,
            commands::windows::open_project_window,
            commands::windows::focus_welcome_window,
            commands::repos::detect_repo,
            commands::repos::add_repos,
            commands::repos::remove_repo,
            commands::repos::update_repo,
            commands::repos::redetect_repo,
            commands::repos::refresh_repo_frameworks,
            commands::repos::save_repo_layout,
            commands::files::repo_list_dir,
            commands::files::repo_read_file,
            commands::files::repo_write_file,
            commands::git::git_status,
            commands::git::git_init,
            commands::git::git_branches,
            commands::git::git_checkout,
            commands::git::git_create_branch,
            commands::git::git_rename_branch,
            commands::git::git_delete_branch,
            commands::git::git_merge,
            commands::git::git_fetch,
            commands::git::git_pull,
            commands::settings::set_editor,
            commands::settings::set_language,
            i18n::set_ui_locale,
            commands::settings::set_notifications,
            commands::settings::open_in_editor,
            commands::processes::start_command,
            commands::processes::stop_process,
            commands::processes::list_processes,
            commands::processes::process_logs,
            commands::processes::clear_process_logs,
            commands::processes::forget_process,
            commands::processes::check_port,
            commands::terminals::terminal_open,
            commands::terminals::terminal_write,
            commands::terminals::terminal_resize,
            commands::terminals::terminal_close,
            commands::usage::claude_usage,
            commands::usage::claude_usage_cached,
            commands::usage::account_usage,
            commands::profiles::create_profile_account,
            commands::profiles::prepare_profile,
            commands::profiles::start_profile_login,
            commands::profiles::submit_login_code,
            commands::profiles::reopen_login_url,
            commands::profiles::cancel_profile_login,
            commands::profiles::verify_profile,
            commands::profiles::profile_status,
            commands::profiles::resync_profile,
            commands::sessions::list_sessions,
            commands::sessions::create_session,
            commands::sessions::session_history,
            commands::sessions::send_session_prompt,
            commands::sessions::stop_session,
            commands::sessions::update_session,
            commands::sessions::duplicate_session,
            commands::sessions::archive_session,
            commands::sessions::archive_idle_sessions,
            commands::keep_awake::keep_awake_state,
            commands::files::search_file_names,
            commands::files::search_in_files,
            commands::keep_awake::set_keep_awake,
            commands::sessions::delete_session,
            commands::sessions::session_diff,
            commands::sessions::session_folders,
            commands::sessions::save_pasted_file,
            commands::sessions::attachment_bytes,
            commands::sessions::save_download,
            commands::sessions::attachment_path_of,
            commands::sessions::session_send_now,
            commands::sessions::session_remove_pending,
            commands::sessions::session_answer_approval,
            commands::wiki::wiki_tree,
            commands::wiki::wiki_root,
            commands::wiki::wiki_read,
            commands::wiki::wiki_write,
            commands::wiki::wiki_create,
            commands::wiki::wiki_rename,
            commands::wiki::wiki_move,
            commands::wiki::wiki_delete,
            commands::sessions::session_commit,
            commands::plans::list_plans,
            commands::plans::plan_text,
            commands::plans::update_plan,
            commands::plans::reorder_plans,
            commands::plans::plan_action,
            commands::plans::send_to_plan,
            commands::plans::set_queue_paused,
            commands::plans::set_project_queue,
            commands::sessions::session_merge,
            commands::sessions::session_remove_worktrees,
            commands::settings::get_settings,
            commands::settings::create_account,
            commands::settings::update_account,
            commands::settings::delete_account,
            commands::settings::set_model_enabled,
            commands::settings::set_default_model,
            commands::settings::refresh_model_catalog,
            commands::settings::set_max_parallel_sessions,
            commands::settings::set_project_account,
            commands::settings::set_project_color,
            commands::remote::server_mode_get,
            commands::remote::server_mode_set,
            commands::remote::server_pairing_code,
            commands::remote::server_revoke_client,
            commands::remote::server_launch_at_login,
            commands::remote::control_mcp_get,
            commands::remote::control_mcp_set,
            commands::remote::control_mcp_new_token,
            commands::remote::remote_servers,
            commands::remote::remote_server_add,
            commands::remote::remote_server_update,
            commands::remote::remote_server_remove,
            commands::remote::remote_reconnect,
            commands::remote::remote_call,
            commands::remote::remote_terminal_open,
            commands::remote::remote_upload,
            commands::remote::remote_copy_account,
            commands::remote::remote_server_info,
            commands::remote::open_remote_project_window,
        ])
        .build(tauri::generate_context!())
        .expect("error while building claude-storm");

    app.run(|handle, event| {
        if let RunEvent::ExitRequested { code: None, api, .. } = &event {
            // A server keeps running with no window (Cmd+Q still quits: it sends a code).
            if !no_windows_left(handle) || keeps_running(handle) {
                api.prevent_exit();
            }
        }
        #[cfg(target_os = "macos")]
        if let RunEvent::Reopen { has_visible_windows: false, .. } = &event {
            let _ = show_welcome(handle);
        }
        if let RunEvent::Exit = event {
            handle.state::<ProcessManager>().kill_all_blocking();
            handle.state::<TerminalManager>().close_all();
            handle.state::<SessionManager>().kill_all();
            handle.state::<keep_awake::KeepAwake>().stop();
            handle.state::<LoginManager>().cancel_all();
        }
    });
}

/// True while this machine is in server mode.
fn server_mode<R: tauri::Runtime>(app: &tauri::AppHandle<R>) -> bool {
    app.try_state::<Store>().is_some_and(|s| s.read(|d| d.server.enabled))
}

/// True while someone outside the local windows may be using the app: remote clients or an
/// assistant connected to the control MCP.
fn keeps_running<R: tauri::Runtime>(app: &tauri::AppHandle<R>) -> bool {
    server_mode(app) || app.try_state::<Store>().is_some_and(|s| s.read(|d| d.control.enabled))
}

/// App data folder; debug builds accept `CLAUDE_STORM_DATA_DIR` to run a second instance
/// (e.g. a local test server) with its own data.
fn data_dir(default: std::path::PathBuf) -> std::path::PathBuf {
    #[cfg(debug_assertions)]
    if let Ok(dir) = std::env::var("CLAUDE_STORM_DATA_DIR") {
        if !dir.trim().is_empty() {
            return std::path::PathBuf::from(dir);
        }
    }
    default
}
