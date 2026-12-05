//! Desktop notifications for remote sessions whose project has no window open on this machine.
//! (When the window is open, the window itself notifies, exactly as for local projects.)

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use serde_json::Value;
use tauri::{AppHandle, Manager};
use tauri_plugin_notification::NotificationExt;

use super::remote_window_label;
use crate::i18n::tr;
use crate::store::Store;

/// Last (status, number of approvals) seen per server + session.
fn seen() -> &'static Mutex<HashMap<String, (String, usize)>> {
    static SEEN: OnceLock<Mutex<HashMap<String, (String, usize)>>> = OnceLock::new();
    SEEN.get_or_init(Default::default)
}

/// Called with every `session-changed` payload a server sends.
pub fn session_changed(app: &AppHandle, server_id: &str, session: &Value) {
    let field = |k: &str| session.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
    let (id, project_id, status) = (field("id"), field("projectId"), field("status"));
    let approvals = session.get("approvals").and_then(Value::as_array).map(Vec::len).unwrap_or(0);
    let before = seen().lock().unwrap().insert(format!("{server_id}:{id}"), (status.clone(), approvals));

    if app.get_webview_window(&remote_window_label(server_id, &project_id)).is_some() {
        return;
    }
    let mode = app.state::<Store>().read(|d| d.settings.notifications.clone()).unwrap_or_else(|| "background".into());
    if mode == "off" {
        return;
    }
    let Some((before_status, before_approvals)) = before else { return };
    let title = field("title");
    let server = app.state::<super::client::RemoteHub>().info(server_id).map(|i| i.name).unwrap_or_default();

    let (head, body) = if approvals > before_approvals {
        let tool = session
            .get("approvals")
            .and_then(Value::as_array)
            .and_then(|a| a.last())
            .and_then(|a| a.get("toolName"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        if tool == "AskUserQuestion" {
            (tr("Claude has a question", "Claude tiene una pregunta"), tr("Open the session to answer it.", "Abre la sesión para responderla."))
        } else {
            (
                tr("Claude needs your approval", "Claude necesita tu aprobación"),
                format!("{} {tool}", tr("Wants to use", "Quiere usar")),
            )
        }
    } else if before_status == "working" && matches!(status.as_str(), "done" | "waiting" | "error") {
        let head = match status.as_str() {
            "error" => tr("Failed", "Falló"),
            "waiting" => tr("Claude replied", "Claude respondió"),
            _ => tr("Finished", "Terminó"),
        };
        let body = if status == "error" { field("lastError") } else { field("summary") };
        (head, body)
    } else {
        return;
    };
    let _ = app
        .notification()
        .builder()
        .title(format!("{head} · {title} ({server})"))
        .body(if body.is_empty() { tr("Claude finished its turn", "Claude terminó su turno") } else { body })
        .sound("Glass")
        .show();
}
