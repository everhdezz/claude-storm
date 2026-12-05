//! Single place every backend event goes through, so it reaches both the local windows and the
//! remote clients connected to this machine's gateway (server mode).

use serde::Serialize;
use tauri::{AppHandle, Emitter, EventTarget, Manager, Runtime};

use crate::commands::windows::project_window_label;
use crate::remote::server::Gateway;
use crate::remote::REMOTE_LABEL_PREFIX;

/// Emits an event that belongs to one project: its local window and every remote client.
pub fn emit_project<R: Runtime, S: Serialize + ?Sized>(app: &AppHandle<R>, project_id: &str, name: &str, payload: &S) {
    let _ = app.emit_to(project_window_label(project_id).as_str(), name, payload);
    forward(app, name, payload);
}

/// Emits an event for every local window (but not the windows showing a remote server, which
/// get that server's events instead) and every remote client.
pub fn emit_global<R: Runtime, S: Serialize + ?Sized>(app: &AppHandle<R>, name: &str, payload: &S) {
    let _ = app.emit_filter(name, payload, |target| !is_remote_target(target));
    forward(app, name, payload);
}

/// True for the windows that show a project of a remote server.
pub fn is_remote_target(target: &EventTarget) -> bool {
    match target {
        EventTarget::WebviewWindow { label } | EventTarget::Webview { label } | EventTarget::Window { label } => {
            label.starts_with(REMOTE_LABEL_PREFIX)
        }
        _ => false,
    }
}

fn forward<R: Runtime, S: Serialize + ?Sized>(app: &AppHandle<R>, name: &str, payload: &S) {
    if let Some(gateway) = app.try_state::<Gateway>() {
        gateway.publish(name, payload);
    }
}
