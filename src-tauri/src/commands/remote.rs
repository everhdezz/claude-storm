//! Server mode settings (this machine serves others) and the list of remote servers (this machine
//! shows projects of others). None of these are reachable from a remote client.

use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::Value;
use tauri::ipc::Channel;
use tauri::{AppHandle, Manager, State, WebviewUrl, WebviewWindowBuilder};

use crate::error::{AppError, AppResult};
use crate::i18n::tr;
use crate::mcp::control::{self, ControlMcp};
use crate::models::{RemoteServer, DEFAULT_SERVER_PORT};
use crate::remote::client::{RemoteHub, RemoteStatus, ServerInfo};
use crate::remote::server::{self, Gateway, GatewayStatus};
use crate::remote::remote_window_label;
use crate::store::Store;

// ---------- Server mode ----------

/// A paired client, without its token.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClientView {
    pub id: String,
    pub name: String,
    pub created_at: chrono::DateTime<chrono::Utc>,
    pub last_seen: Option<chrono::DateTime<chrono::Utc>>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerModeView {
    pub enabled: bool,
    pub port: u16,
    pub name: String,
    pub default_name: String,
    pub clients: Vec<ClientView>,
    pub status: GatewayStatus,
    /// This machine's Tailscale addresses (what clients type as host).
    pub addresses: Vec<String>,
    /// Starts by itself (without a window) when the user logs in.
    pub launch_at_login: bool,
}

fn server_view(store: &Store, gateway: &Gateway) -> ServerModeView {
    let settings = store.read(|d| d.server.clone());
    ServerModeView {
        enabled: settings.enabled,
        port: settings.port,
        name: settings.name.clone().unwrap_or_default(),
        default_name: crate::remote::host_name(),
        clients: settings
            .clients
            .iter()
            .map(|c| ClientView { id: c.id.clone(), name: c.name.clone(), created_at: c.created_at, last_seen: c.last_seen })
            .collect(),
        status: gateway.status(),
        addresses: server::tailscale_addresses(),
        launch_at_login: launch_agent_path().is_some_and(|p| p.exists()),
    }
}

#[tauri::command]
pub fn server_mode_get(store: State<Store>, gateway: State<Gateway>) -> ServerModeView {
    server_view(&store, &gateway)
}

/// Turns server mode on or off and changes its port or name; restarts the gateway.
#[tauri::command]
pub async fn server_mode_set(app: AppHandle, enabled: bool, port: Option<u16>, name: Option<String>) -> AppResult<ServerModeView> {
    let store = app.state::<Store>();
    let port = port.unwrap_or(DEFAULT_SERVER_PORT);
    if port < 1024 {
        return Err(AppError::msg(tr("Use a port of 1024 or above.", "Usa un puerto de 1024 o mayor.")));
    }
    store.write(|d| {
        d.server.enabled = enabled;
        d.server.port = port;
        d.server.name = name.map(|n| n.trim().to_string()).filter(|n| !n.is_empty());
        Ok(())
    })?;
    server::apply(&app);
    if enabled {
        let _ = crate::commands::keep_awake::set_keep_awake(app.clone(), app.state(), true);
    }
    // The bind result arrives asynchronously; give it a moment so the view shows errors.
    tokio::time::sleep(std::time::Duration::from_millis(150)).await;
    Ok(server_view(&store, &app.state::<Gateway>()))
}

/// A new 6-digit code a client can use to pair within the next 5 minutes.
#[tauri::command]
pub fn server_pairing_code(gateway: State<Gateway>) -> String {
    gateway.new_pairing_code()
}

/// Forgets a paired client and closes its connections.
#[tauri::command]
pub fn server_revoke_client(app: AppHandle, client_id: String) -> AppResult<()> {
    server::revoke(&app, &client_id)
}

const LAUNCH_AGENT: &str = "dev.claudestorm.server";

fn launch_agent_path() -> Option<PathBuf> {
    Some(dirs::home_dir()?.join("Library/LaunchAgents").join(format!("{LAUNCH_AGENT}.plist")))
}

/// Installs or removes the LaunchAgent that opens ClaudeStorm in the background at login.
#[tauri::command]
pub fn server_launch_at_login(store: State<Store>, gateway: State<Gateway>, on: bool) -> AppResult<ServerModeView> {
    if !cfg!(target_os = "macos") {
        return Err(AppError::msg(tr("Only available on macOS.", "Solo disponible en macOS.")));
    }
    let path = launch_agent_path().ok_or_else(|| AppError::msg("No home folder"))?;
    if on {
        let exe = std::env::current_exe()?;
        let exe = exe.to_string_lossy().replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
        let plist = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>{LAUNCH_AGENT}</string>
  <key>ProgramArguments</key>
  <array><string>{exe}</string><string>--background</string></array>
  <key>RunAtLoad</key><true/>
  <key>KeepAlive</key><dict><key>SuccessfulExit</key><false/></dict>
  <key>ProcessType</key><string>Interactive</string>
</dict>
</plist>
"#
        );
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(&path, plist)?;
    } else if path.exists() {
        std::fs::remove_file(&path)?;
    }
    Ok(server_view(&store, &gateway))
}

// ---------- Control MCP (assistants outside the app) ----------

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ControlMcpView {
    pub enabled: bool,
    pub port: u16,
    pub token: Option<String>,
    pub listening: bool,
    pub error: Option<String>,
    /// This machine's Tailscale addresses, for assistants running on another one.
    pub addresses: Vec<String>,
}

fn control_view(app: &AppHandle) -> ControlMcpView {
    let settings = app.state::<Store>().read(|d| d.control.clone());
    let (listening, error) = app.state::<ControlMcp>().status();
    ControlMcpView { enabled: settings.enabled, port: settings.port, token: settings.token, listening, error, addresses: server::tailscale_addresses() }
}

#[tauri::command]
pub fn control_mcp_get(app: AppHandle) -> ControlMcpView {
    control_view(&app)
}

/// Turns the control MCP on or off and changes its port.
#[tauri::command]
pub async fn control_mcp_set(app: AppHandle, enabled: bool, port: u16) -> AppResult<ControlMcpView> {
    if port < 1024 {
        return Err(AppError::msg(tr("Use a port of 1024 or above.", "Usa un puerto de 1024 o mayor.")));
    }
    app.state::<Store>().write(|d| {
        d.control.enabled = enabled;
        d.control.port = port;
        if enabled && d.control.token.is_none() {
            d.control.token = Some(control::new_token());
        }
        Ok(())
    })?;
    control::apply(&app);
    // The bind result arrives asynchronously; give it a moment so the view shows errors.
    tokio::time::sleep(std::time::Duration::from_millis(150)).await;
    Ok(control_view(&app))
}

/// Replaces the token: assistants using the old one stop working right away.
#[tauri::command]
pub fn control_mcp_new_token(app: AppHandle) -> AppResult<ControlMcpView> {
    app.state::<Store>().write(|d| {
        d.control.token = Some(control::new_token());
        Ok(())
    })?;
    Ok(control_view(&app))
}

// ---------- Client side: remote servers ----------

/// A saved server plus its live connection state (never includes the token).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteServerView {
    pub id: String,
    pub name: String,
    pub host: String,
    pub port: u16,
    pub status: Option<RemoteStatus>,
}

fn servers_view(store: &Store, hub: &RemoteHub) -> Vec<RemoteServerView> {
    let statuses = hub.statuses();
    store.read(|d| {
        d.remote_servers
            .iter()
            .map(|s| RemoteServerView {
                id: s.id.clone(),
                name: s.name.clone(),
                host: s.host.clone(),
                port: s.port,
                status: statuses.iter().find(|st| st.server_id == s.id).cloned(),
            })
            .collect()
    })
}

#[tauri::command]
pub fn remote_servers(store: State<Store>, hub: State<RemoteHub>) -> Vec<RemoteServerView> {
    servers_view(&store, &hub)
}

/// Pairs with a server using the code it shows, saves it and connects.
#[tauri::command]
pub async fn remote_server_add(app: AppHandle, host: String, port: Option<u16>, code: String) -> AppResult<Vec<RemoteServerView>> {
    let host = host.trim().to_string();
    if host.is_empty() {
        return Err(AppError::msg(tr("Type the server's address.", "Escribe la dirección del servidor.")));
    }
    let port = port.unwrap_or(DEFAULT_SERVER_PORT);
    let (token, name) = crate::remote::client::pair(&host, port, &code, &crate::remote::host_name()).await.map_err(AppError::msg)?;
    let id = uuid::Uuid::new_v4().simple().to_string()[..12].to_string();
    let store = app.state::<Store>();
    store.write(|d| {
        d.remote_servers.push(RemoteServer { id: id.clone(), name, host, port, token });
        Ok(())
    })?;
    let hub = app.state::<RemoteHub>();
    hub.ensure(&app, &id);
    Ok(servers_view(&store, &hub))
}

/// Changes a server's address (e.g. its Tailscale name) and reconnects.
#[tauri::command]
pub fn remote_server_update(app: AppHandle, store: State<Store>, hub: State<RemoteHub>, id: String, host: String, port: u16) -> AppResult<Vec<RemoteServerView>> {
    store.write(|d| {
        let s = d.remote_servers.iter_mut().find(|s| s.id == id).ok_or_else(|| AppError::NotFound(format!("server {id}")))?;
        s.host = host.trim().to_string();
        s.port = port;
        Ok(())
    })?;
    hub.reconnect(&app, &id);
    Ok(servers_view(&store, &hub))
}

/// Forgets a server and closes its windows.
#[tauri::command]
pub fn remote_server_remove(app: AppHandle, store: State<Store>, hub: State<RemoteHub>, id: String) -> AppResult<Vec<RemoteServerView>> {
    hub.remove(&id);
    store.write(|d| {
        d.remote_servers.retain(|s| s.id != id);
        Ok(())
    })?;
    let prefix = format!("{}{id}-", crate::remote::REMOTE_LABEL_PREFIX);
    for (label, window) in app.webview_windows() {
        if label.starts_with(&prefix) {
            let _ = window.close();
        }
    }
    Ok(servers_view(&store, &hub))
}

#[tauri::command]
pub fn remote_reconnect(app: AppHandle, hub: State<RemoteHub>, id: String) {
    hub.reconnect(&app, &id);
}

/// Runs a command on a remote server (what `call()` does in a remote project's window).
#[tauri::command]
pub async fn remote_call(hub: State<'_, RemoteHub>, server_id: String, cmd: String, args: Option<Value>) -> Result<Value, String> {
    hub.call(&server_id, &cmd, args.unwrap_or(Value::Null)).await
}

/// Opens a terminal on a remote server, streaming its output to `on_event`.
#[tauri::command]
pub async fn remote_terminal_open(
    hub: State<'_, RemoteHub>,
    server_id: String,
    project_id: String,
    cwd: String,
    cols: u16,
    rows: u16,
    on_event: Channel<Value>,
) -> Result<Value, String> {
    let stream_id = uuid::Uuid::new_v4().simple().to_string();
    hub.add_stream(&server_id, &stream_id, on_event)?;
    let args = serde_json::json!({ "projectId": project_id, "cwd": cwd, "cols": cols, "rows": rows, "streamId": stream_id });
    let result = hub.call(&server_id, "terminal_open", args).await;
    if result.is_err() {
        hub.remove_stream(&server_id, &stream_id);
    }
    result
}

/// Largest file that can be sent to a server as an attachment.
const MAX_UPLOAD: u64 = 100 * 1024 * 1024;

/// Copies files of this machine to a server and returns their paths over there.
#[tauri::command]
pub async fn remote_upload(hub: State<'_, RemoteHub>, server_id: String, paths: Vec<String>) -> Result<Vec<String>, String> {
    use base64::Engine;
    let mut out = Vec::with_capacity(paths.len());
    for path in paths {
        let file = Path::new(&path);
        let meta = std::fs::metadata(file).map_err(|e| format!("{path}: {e}"))?;
        if meta.is_dir() {
            return Err(tr("Folders cannot be attached to a remote server.", "No se pueden adjuntar carpetas en un servidor remoto."));
        }
        if meta.len() > MAX_UPLOAD {
            return Err(format!("{path}: {}", tr("file too large (100 MB max).", "archivo demasiado grande (máx. 100 MB).")));
        }
        let bytes = std::fs::read(file).map_err(|e| format!("{path}: {e}"))?;
        let name = file.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "archivo".into());
        let data = base64::engine::general_purpose::STANDARD.encode(bytes);
        let remote = hub.call(&server_id, "save_pasted_file", serde_json::json!({ "name": name, "data": data })).await?;
        out.push(remote.as_str().unwrap_or_default().to_string());
    }
    Ok(out)
}

/// Copies an API-key account of this machine to a server: the key is read from this machine's
/// keychain and stored in the server's, without passing through the UI. Subscription profiles
/// are not copied (their refresh tokens rotate; log in on the server instead).
#[tauri::command]
pub async fn remote_copy_account(app: AppHandle, server_id: String, account_id: String) -> AppResult<String> {
    let account = app
        .state::<Store>()
        .read(|d| d.accounts.iter().find(|a| a.id == account_id).cloned())
        .ok_or_else(|| AppError::NotFound(format!("account {account_id}")))?;
    if account.kind != crate::models::AccountKind::ApiKey {
        return Err(AppError::msg(tr(
            "Only API-key accounts can be copied. Log in to subscriptions from the server's window.",
            "Solo se pueden copiar cuentas con API key. Las suscripciones se inician desde la ventana del servidor.",
        )));
    }
    let secret = crate::accounts::read_secret(&account.id)?;
    let hub = app.state::<RemoteHub>();
    let existing = hub.call(&server_id, "get_settings", Value::Null).await.map_err(AppError::msg)?;
    let hint = crate::accounts::hint(&secret);
    let duplicate = existing
        .get("accounts")
        .and_then(Value::as_array)
        .is_some_and(|list| list.iter().any(|a| a.get("kind").and_then(Value::as_str) == Some("apiKey") && a.get("tokenHint").and_then(Value::as_str) == Some(hint.as_str())));
    if duplicate {
        return Err(AppError::msg(tr("The server already has an account with this API key.", "El servidor ya tiene una cuenta con esta API key.")));
    }
    let input = serde_json::json!({
        "input": { "alias": account.alias, "kind": "apiKey", "secret": secret, "defaultModel": account.default_model }
    });
    hub.call(&server_id, "create_account", input).await.map_err(AppError::msg)?;
    Ok(account.alias)
}

/// Name, version and home folder the server reported (None while it never connected).
#[tauri::command]
pub fn remote_server_info(hub: State<RemoteHub>, server_id: String) -> Option<ServerInfo> {
    hub.info(&server_id)
}

/// Opens (or focuses) the window of a remote server's project.
#[tauri::command]
pub fn open_remote_project_window(app: AppHandle, server_id: String, project_id: String, title: Option<String>) -> AppResult<()> {
    let label = remote_window_label(&server_id, &project_id);
    if let Some(window) = app.get_webview_window(&label) {
        let _ = window.unminimize();
        window.show()?;
        window.set_focus()?;
    } else {
        let server = app.state::<Store>().read(|d| d.remote_servers.iter().find(|s| s.id == server_id).map(|s| s.name.clone())).unwrap_or_default();
        let builder = WebviewWindowBuilder::new(&app, &label, WebviewUrl::App("index.html".into()))
            .title(format!("{} — {server} — ClaudeStorm", title.unwrap_or_default()))
            .inner_size(1360.0, 880.0)
            .min_inner_size(960.0, 640.0)
            .center();
        #[cfg(target_os = "macos")]
        let builder = builder
            .title_bar_style(tauri::TitleBarStyle::Overlay)
            .hidden_title(true)
            .traffic_light_position(tauri::LogicalPosition::new(16.0, 22.0));
        builder.build()?;
    }
    if let Some(welcome) = app.get_webview_window(crate::commands::windows::WELCOME_LABEL) {
        let _ = welcome.close();
    }
    Ok(())
}

// ---------- Served to remote clients ----------

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DirEntry {
    pub name: String,
    pub path: String,
    pub is_repo: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DirListing {
    pub path: String,
    pub parent: Option<String>,
    pub dirs: Vec<DirEntry>,
}

/// Sub-folders of a folder of this machine (the home folder when `path` is empty), for the
/// folder picker of remote clients. Hidden folders are skipped.
pub fn list_dirs(path: Option<String>) -> AppResult<DirListing> {
    let dir = match path.filter(|p| !p.trim().is_empty()) {
        Some(p) => PathBuf::from(p),
        None => dirs::home_dir().ok_or_else(|| AppError::msg("No home folder"))?,
    };
    let mut dirs: Vec<DirEntry> = std::fs::read_dir(&dir)?
        .filter_map(Result::ok)
        .filter(|e| e.file_type().map(|t| t.is_dir()).unwrap_or(false))
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            if name.starts_with('.') {
                return None;
            }
            let path = e.path();
            Some(DirEntry { name, is_repo: path.join(".git").exists(), path: path.to_string_lossy().to_string() })
        })
        .collect();
    dirs.sort_by_key(|d| d.name.to_lowercase());
    Ok(DirListing {
        path: dir.to_string_lossy().to_string(),
        parent: dir.parent().map(|p| p.to_string_lossy().to_string()),
        dirs,
    })
}

#[cfg(test)]
mod tests {
    use super::list_dirs;

    #[test]
    fn lists_visible_subfolders_and_marks_repos() {
        let root = std::env::temp_dir().join(format!("cs-dirs-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(root.join("b-repo/.git")).unwrap();
        std::fs::create_dir_all(root.join("a")).unwrap();
        std::fs::create_dir_all(root.join(".hidden")).unwrap();
        std::fs::write(root.join("file.txt"), "x").unwrap();
        let listing = list_dirs(Some(root.to_string_lossy().to_string())).unwrap();
        let names: Vec<_> = listing.dirs.iter().map(|d| (d.name.as_str(), d.is_repo)).collect();
        assert_eq!(names, vec![("a", false), ("b-repo", true)]);
        std::fs::remove_dir_all(root).unwrap();
    }
}
