//! Tools that let the chats of a project see each other and exchange messages.

use serde_json::{json, Value};
use tauri::{AppHandle, Manager, Runtime};

use super::control_tools;
use super::tools::pretty;
use crate::error::{AppError, AppResult};
use crate::models::{Project, Session};
use crate::sessions::manager::{ChatDelivery, SessionManager};
use crate::store::Store;

const DEFAULT_MESSAGES: usize = 10;

pub fn definitions() -> Vec<Value> {
    let chat = json!({ "type": "string", "description": "Chat id from chats_list" });
    vec![
        json!({
            "name": "chats_list",
            "description": "The other chats of this project (each one is a Claude working in parallel for the same user): id, title, status, mode, branch, repos, summary and files touched.",
            "inputSchema": { "type": "object", "properties": {} },
            "annotations": { "readOnlyHint": true }
        }),
        json!({
            "name": "chat_read",
            "description": "State and last messages of another chat of this project, without interrupting it or using a turn of it.",
            "inputSchema": {
                "type": "object",
                "properties": { "chat": chat.clone(), "messages": { "type": "integer", "description": "How many of the last messages (default 10, max 100)" } },
                "required": ["chat"]
            },
            "annotations": { "readOnlyHint": true }
        }),
        json!({
            "name": "chat_send",
            "description": "Sends a message to another chat of this project and returns right away. An idle chat starts a turn with it; a busy one gets it when its turn ends. Its reply, if any, reaches you as a new message in a later turn: do not wait or poll for it.",
            "inputSchema": {
                "type": "object",
                "properties": { "chat": chat, "message": { "type": "string", "description": "Self-contained message: the other chat does not see your conversation" } },
                "required": ["chat", "message"]
            }
        }),
    ]
}

pub fn call<R: Runtime>(app: &AppHandle<R>, me: &Session, project: &Project, name: &str, args: &Value) -> AppResult<String> {
    let store = app.state::<Store>();
    let need = |key: &str| {
        let value = args.get(key).and_then(Value::as_str).map(str::trim).filter(|v| !v.is_empty());
        value.ok_or_else(|| AppError::msg(format!("{key} is required")))
    };
    match name {
        "chats_list" => Ok(list(&store, me, project)),
        "chat_read" => {
            let target = peer(&store, me, need("chat")?)?;
            let messages = args.get("messages").and_then(Value::as_u64).map_or(DEFAULT_MESSAGES, |n| n as usize);
            control_tools::read(&store, &target.id, messages)
        }
        "chat_send" => {
            let target = peer(&store, me, need("chat")?)?;
            let delivery = app.state::<SessionManager>().send_from_chat(app, me, &target.id, need("message")?.to_string())?;
            Ok(match delivery {
                ChatDelivery::Started => "Delivered: that chat is starting on it. Any reply arrives as a new message; finish your turn normally.",
                ChatDelivery::Queued => "Queued: that chat is busy and gets it when its current turn ends. Any reply arrives as a new message; finish your turn normally.",
                ChatDelivery::Held => "Held: that chat was stopped by the user or ended with an error, so it is not woken up. The message waits there until the user resumes it; tell them if it matters.",
            }
            .into())
        }
        _ => Err(AppError::msg(format!("Unknown tool {name}"))),
    }
}

/// Another live chat of the caller's project.
fn peer(store: &Store, me: &Session, id: &str) -> AppResult<Session> {
    if id == me.id {
        return Err(AppError::msg("That is this chat."));
    }
    store
        .read(|d| d.sessions.iter().find(|s| s.id == id && s.project_id == me.project_id && !s.archived).cloned())
        .ok_or_else(|| AppError::msg("No such chat in this project (or it is archived). Call chats_list."))
}

fn list(store: &Store, me: &Session, project: &Project) -> String {
    let mut others: Vec<Session> =
        store.read(|d| d.sessions.iter().filter(|s| s.project_id == me.project_id && s.id != me.id && !s.archived).cloned().collect());
    others.sort_by(|a, b| b.last_activity_at.cmp(&a.last_activity_at));
    let rows: Vec<Value> = others
        .iter()
        .map(|s| {
            let repos: Vec<&str> = project.repos.iter().filter(|r| s.repo_ids.contains(&r.id)).map(|r| r.name.as_str()).collect();
            json!({
                "id": s.id,
                "title": s.title,
                "status": s.status,
                "waitingForUser": !s.approvals.is_empty(),
                "mode": s.mode,
                "branch": s.branch,
                "repos": repos,
                "summary": s.summary,
                "filesTouched": s.files_touched,
                "lastActivityAt": s.last_activity_at,
            })
        })
        .collect();
    pretty(&json!({ "you": me.id, "chats": rows }))
}
