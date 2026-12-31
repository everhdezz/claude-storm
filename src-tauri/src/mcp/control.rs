//! Control MCP: lets a Claude Code outside the app (an assistant on this machine or on another one
//! of the tailnet) drive ClaudeStorm: list projects and chats, talk to them and answer their prompts.
//!
//! Off by default. Unlike the per-session server it has a fixed port and one persistent bearer
//! token. Peers outside loopback and Tailscale are refused, like in server mode.

use std::sync::Mutex;
use std::time::Duration;

use serde_json::Value;
use tauri::{AppHandle, Manager, Runtime};
use tokio::net::{TcpListener, TcpStream};

use super::{control_tools, error_response, read_request, respond, rpc, Request};
use crate::remote::{allowed_peer, same_secret};
use crate::store::Store;

/// Name assistants register it with. ClaudeStorm's own chats have it blocked under this name.
pub const SERVER_NAME: &str = "claudestorm-control";

const PATH: &str = "/mcp";
/// A request must arrive whole within this time.
const READ_TIMEOUT: Duration = Duration::from_secs(30);

/// State of the control server, managed by Tauri.
#[derive(Default)]
pub struct ControlMcp {
    task: Mutex<Option<tauri::async_runtime::JoinHandle<()>>>,
    /// Whether it is listening, and why not when it failed.
    status: Mutex<(bool, Option<String>)>,
}

impl ControlMcp {
    pub fn status(&self) -> (bool, Option<String>) {
        self.status.lock().unwrap().clone()
    }
}

/// A new 64-digit hex token.
pub fn new_token() -> String {
    format!("{}{}", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple())
}

/// Starts, restarts or stops the server to match the saved settings.
pub fn apply<R: Runtime>(app: &AppHandle<R>) {
    let control = app.state::<ControlMcp>();
    let mut task = control.task.lock().unwrap();
    let previous = task.take();
    if let Some(previous) = &previous {
        previous.abort();
    }
    *control.status.lock().unwrap() = (false, None);
    let settings = app.state::<Store>().read(|d| d.control.clone());
    if !settings.enabled {
        return;
    }
    let app = app.clone();
    *task = Some(tauri::async_runtime::spawn(async move {
        // The previous listener must be gone before its port can be taken again.
        if let Some(previous) = previous {
            let _ = previous.await;
        }
        let bound = TcpListener::bind(("0.0.0.0", settings.port)).await;
        *app.state::<ControlMcp>().status.lock().unwrap() = (bound.is_ok(), bound.as_ref().err().map(|e| e.to_string()));
        let Ok(listener) = bound else { return };
        loop {
            let Ok((stream, peer)) = listener.accept().await else {
                tokio::time::sleep(Duration::from_millis(100)).await;
                continue;
            };
            if !allowed_peer(peer.ip()) {
                eprintln!("[control] refused {peer}: not loopback or Tailscale");
                continue;
            }
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                let _ = serve(app, stream).await;
            });
        }
    }));
}

/// Whether the `Authorization` header carries the saved token.
fn authorized(store: &Store, header: Option<&str>) -> bool {
    let sent = header.and_then(|h| h.split_once(' ')).filter(|(scheme, _)| scheme.eq_ignore_ascii_case("bearer")).map(|(_, t)| t.trim());
    let token = store.read(|d| d.control.token.clone()).filter(|t| !t.is_empty());
    matches!((sent, token), (Some(sent), Some(token)) if same_secret(sent, &token))
}

async fn serve<R: Runtime>(app: AppHandle<R>, mut stream: TcpStream) -> std::io::Result<()> {
    let Ok(request) = tokio::time::timeout(READ_TIMEOUT, read_request(&mut stream)).await else { return Ok(()) };
    let Some(Request { method, path, authorization, body }) = request? else {
        return respond(&mut stream, 400, None).await;
    };
    if path != PATH {
        return respond(&mut stream, 404, None).await;
    }
    if !authorized(&app.state::<Store>(), authorization.as_deref()) {
        return respond(&mut stream, 401, None).await;
    }
    match method.as_str() {
        "POST" => {
            let Ok(message) = serde_json::from_slice::<Value>(&body) else {
                return respond(&mut stream, 400, Some(error_response(Value::Null, -32700, "Parse error"))).await;
            };
            let app = &app;
            let reply = rpc(message, SERVER_NAME, control_tools::INSTRUCTIONS, control_tools::definitions, |name, args| async move {
                control_tools::call(app, &name, &args).await
            })
            .await;
            let status = if reply.is_some() { 200 } else { 202 };
            respond(&mut stream, status, reply).await
        }
        // No server-initiated stream; there is no MCP session to tear down.
        "DELETE" => respond(&mut stream, 200, None).await,
        _ => respond(&mut stream, 405, None).await,
    }
}
