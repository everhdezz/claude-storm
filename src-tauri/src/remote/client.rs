//! Client side: one connection per remote server, shared by every window of this app.
//!
//! Windows of a remote project call `remote_call` instead of invoking commands locally; the hub
//! forwards the call and re-emits the server's events to that server's windows only. It keeps
//! reconnecting with backoff and resumes from the last event it saw, so a laptop that sleeps or
//! changes network catches up without losing anything that is still in the server's buffer.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde::Serialize;
use serde_json::Value;
use tauri::ipc::Channel;
use tauri::{AppHandle, Emitter, EventTarget, Manager};
use tokio::sync::{mpsc, oneshot, watch, Notify};
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::tungstenite::Message;

use super::{ClientMsg, ServerMsg, MAX_MESSAGE_BYTES, PROTOCOL_VERSION, REMOTE_LABEL_PREFIX};
use crate::i18n::tr;
use crate::models::RemoteServer;
use crate::store::Store;

/// Sent to every window whenever a server connects, disconnects or must be reloaded.
pub const REMOTE_STATUS: &str = "remote-status";
/// Sent to every window when a server's project list changed (the welcome window lists them).
pub const REMOTE_PROJECTS_CHANGED: &str = "remote-projects-changed";

const CONNECT_TIMEOUT: Duration = Duration::from_secs(8);
/// How long a call waits for the server to (re)connect before failing.
const CALL_WAIT: Duration = Duration::from_secs(15);
const PING_EVERY: Duration = Duration::from_secs(10);
/// Silence after which the connection is considered dead (laptop slept, network changed).
const IDLE_LIMIT: Duration = Duration::from_secs(30);
const MAX_BACKOFF: Duration = Duration::from_secs(15);

/// What the server said about itself when the connection opened.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerInfo {
    pub name: String,
    pub version: String,
    pub home: String,
}

/// Connection state of a server, as the UI shows it.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteStatus {
    pub server_id: String,
    /// "connecting", "connected" or "disconnected".
    pub state: &'static str,
    pub error: Option<String>,
    /// The client missed events that are no longer available: windows must reload their data.
    pub resync: bool,
    pub info: Option<ServerInfo>,
}

#[derive(Default)]
struct LinkState {
    state: &'static str,
    error: Option<String>,
    info: Option<ServerInfo>,
    last_seq: Option<u64>,
    epoch: Option<String>,
    tx: Option<mpsc::UnboundedSender<Message>>,
}

struct Link {
    server_id: String,
    state: Mutex<LinkState>,
    pending: Mutex<HashMap<u64, oneshot::Sender<Result<Value, String>>>>,
    streams: Mutex<HashMap<String, Channel<Value>>>,
    next_id: AtomicU64,
    connected: watch::Sender<bool>,
    stop: Notify,
    stopped: AtomicBool,
}

impl Link {
    fn status(&self, resync: bool) -> RemoteStatus {
        let s = self.state.lock().unwrap();
        RemoteStatus { server_id: self.server_id.clone(), state: s.state, error: s.error.clone(), resync, info: s.info.clone() }
    }

    /// Fails every call in flight and ends every terminal stream (the connection is gone).
    fn drop_in_flight(&self) {
        for (_, tx) in self.pending.lock().unwrap().drain() {
            let _ = tx.send(Err(tr("The connection with the server was lost.", "Se perdió la conexión con el servidor.")));
        }
        for (_, channel) in self.streams.lock().unwrap().drain() {
            let _ = channel.send(serde_json::json!({ "kind": "exit" }));
        }
    }
}

/// All remote servers this app is connected to.
#[derive(Default)]
pub struct RemoteHub {
    links: Mutex<HashMap<String, Arc<Link>>>,
}

impl RemoteHub {
    /// Connects to every saved server (at startup).
    pub fn start_all(&self, app: &AppHandle) {
        let ids: Vec<String> = app.state::<Store>().read(|d| d.remote_servers.iter().map(|s| s.id.clone()).collect());
        for id in ids {
            self.ensure(app, &id);
        }
    }

    /// Starts the connection loop of a server unless it is already running.
    pub fn ensure(&self, app: &AppHandle, server_id: &str) {
        let mut links = self.links.lock().unwrap();
        if links.contains_key(server_id) {
            return;
        }
        let (connected, _) = watch::channel(false);
        let link = Arc::new(Link {
            server_id: server_id.to_string(),
            state: Mutex::new(LinkState { state: "connecting", ..Default::default() }),
            pending: Mutex::new(HashMap::new()),
            streams: Mutex::new(HashMap::new()),
            next_id: AtomicU64::new(1),
            connected,
            stop: Notify::new(),
            stopped: AtomicBool::new(false),
        });
        links.insert(server_id.to_string(), link.clone());
        let app = app.clone();
        tauri::async_runtime::spawn(run(app, link));
    }

    /// Stops and forgets a server's connection.
    pub fn remove(&self, server_id: &str) {
        if let Some(link) = self.links.lock().unwrap().remove(server_id) {
            link.stopped.store(true, Ordering::SeqCst);
            link.stop.notify_one();
            if let Some(tx) = link.state.lock().unwrap().tx.take() {
                let _ = tx.send(Message::Close(None));
            }
            link.drop_in_flight();
        }
    }

    /// Reconnects now (after the address or token changed, or when the user asks).
    pub fn reconnect(&self, app: &AppHandle, server_id: &str) {
        self.remove(server_id);
        self.ensure(app, server_id);
    }

    pub fn statuses(&self) -> Vec<RemoteStatus> {
        self.links.lock().unwrap().values().map(|l| l.status(false)).collect()
    }

    fn link(&self, server_id: &str) -> Result<Arc<Link>, String> {
        self.links
            .lock()
            .unwrap()
            .get(server_id)
            .cloned()
            .ok_or_else(|| tr("That server is no longer configured.", "Ese servidor ya no está configurado."))
    }

    /// Runs a command on a server and returns its result.
    pub async fn call(&self, server_id: &str, cmd: &str, args: Value) -> Result<Value, String> {
        let link = self.link(server_id)?;
        let mut connected = link.connected.subscribe();
        if tokio::time::timeout(CALL_WAIT, connected.wait_for(|c| *c)).await.is_err() {
            let name = link.state.lock().unwrap().info.as_ref().map(|i| i.name.clone()).unwrap_or_default();
            return Err(format!("{} {name}", tr("No connection with the server", "Sin conexión con el servidor")).trim().to_string());
        }
        let id = link.next_id.fetch_add(1, Ordering::SeqCst);
        let (tx, rx) = oneshot::channel();
        link.pending.lock().unwrap().insert(id, tx);
        let text = serde_json::to_string(&ClientMsg::Call { id, cmd: cmd.to_string(), args }).map_err(|e| e.to_string())?;
        let sent = link.state.lock().unwrap().tx.as_ref().is_some_and(|w| w.send(Message::Text(text)).is_ok());
        if !sent {
            link.pending.lock().unwrap().remove(&id);
            return Err(tr("The connection with the server was lost.", "Se perdió la conexión con el servidor."));
        }
        rx.await.unwrap_or_else(|_| Err(tr("The connection with the server was lost.", "Se perdió la conexión con el servidor.")))
    }

    /// Routes a terminal's output (tagged `stream_id` by the server) to a local channel.
    pub fn add_stream(&self, server_id: &str, stream_id: &str, channel: Channel<Value>) -> Result<(), String> {
        self.link(server_id)?.streams.lock().unwrap().insert(stream_id.to_string(), channel);
        Ok(())
    }

    pub fn remove_stream(&self, server_id: &str, stream_id: &str) {
        if let Ok(link) = self.link(server_id) {
            link.streams.lock().unwrap().remove(stream_id);
        }
    }

    /// Last info a server sent (name, home folder, version).
    pub fn info(&self, server_id: &str) -> Option<ServerInfo> {
        self.link(server_id).ok()?.state.lock().unwrap().info.clone()
    }
}

fn emit_status(app: &AppHandle, link: &Link, resync: bool) {
    let _ = app.emit(REMOTE_STATUS, link.status(resync));
}

fn set_state(link: &Link, state: &'static str, error: Option<String>) {
    let mut s = link.state.lock().unwrap();
    s.state = state;
    s.error = error;
    if state != "connected" {
        s.tx = None;
    }
}

async fn run(app: AppHandle, link: Arc<Link>) {
    let mut delay = Duration::from_secs(1);
    let mut ever_connected = false;
    loop {
        if link.stopped.load(Ordering::SeqCst) {
            break;
        }
        let Some(server) = app.state::<Store>().read(|d| d.remote_servers.iter().find(|s| s.id == link.server_id).cloned()) else {
            break;
        };
        let previous_error = link.state.lock().unwrap().error.clone();
        set_state(&link, "connecting", previous_error);
        emit_status(&app, &link, false);
        let result = session(&app, &link, &server, &mut ever_connected).await;
        let _ = link.connected.send_replace(false);
        let error = match result {
            Ok(()) => {
                delay = Duration::from_secs(1);
                None
            }
            Err(err) => {
                eprintln!("[remote] {} ({}:{}): {err}", server.name, server.host, server.port);
                Some(err)
            }
        };
        set_state(&link, "disconnected", error);
        link.drop_in_flight();
        if link.stopped.load(Ordering::SeqCst) {
            break;
        }
        emit_status(&app, &link, false);
        tokio::select! {
            _ = tokio::time::sleep(delay) => {}
            _ = link.stop.notified() => break,
        }
        delay = (delay * 2).min(MAX_BACKOFF);
    }
}

fn ws_config() -> WebSocketConfig {
    WebSocketConfig { max_message_size: Some(MAX_MESSAGE_BYTES), max_frame_size: Some(MAX_MESSAGE_BYTES), ..Default::default() }
}

/// URL of a server's gateway.
fn url(host: &str, port: u16) -> String {
    let host = host.trim();
    if host.contains(':') && !host.starts_with('[') {
        format!("ws://[{host}]:{port}/")
    } else {
        format!("ws://{host}:{port}/")
    }
}

/// Opens a connection, trades `msg` for the server's first answer and returns both halves.
async fn open(
    host: &str,
    port: u16,
    msg: &ClientMsg,
) -> Result<(ServerMsg, tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>), String> {
    let unreachable = || tr("Could not reach the server (is it on and in server mode?).", "No se pudo llegar al servidor (¿está encendido y en modo servidor?).");
    let (mut ws, _) = tokio::time::timeout(CONNECT_TIMEOUT, tokio_tungstenite::connect_async_with_config(url(host, port), Some(ws_config()), true))
        .await
        .map_err(|_| unreachable())?
        .map_err(|e| {
            eprintln!("[remote] connect {host}:{port}: {e}");
            unreachable()
        })?;
    ws.send(Message::Text(serde_json::to_string(msg).map_err(|e| e.to_string())?)).await.map_err(|e| e.to_string())?;
    let first = tokio::time::timeout(CONNECT_TIMEOUT, async {
        while let Some(Ok(m)) = ws.next().await {
            if let Message::Text(text) = m {
                return serde_json::from_str::<ServerMsg>(&text).ok();
            }
        }
        None
    })
    .await
    .map_err(|_| unreachable())?
    .ok_or_else(unreachable)?;
    if let ServerMsg::Error { message } = first {
        return Err(message);
    }
    Ok((first, ws))
}

/// Trades a pairing code for a token; returns (token, server name).
pub async fn pair(host: &str, port: u16, code: &str, client_name: &str) -> Result<(String, String), String> {
    let msg = ClientMsg::Pair { code: code.trim().to_string(), client_name: client_name.to_string() };
    match open(host, port, &msg).await?.0 {
        ServerMsg::Paired { token, name } => Ok((token, name)),
        _ => Err(tr("Unexpected answer from the server.", "Respuesta inesperada del servidor.")),
    }
}

/// One connection, from hello until it drops. Ok when it was established at some point.
async fn session(app: &AppHandle, link: &Arc<Link>, server: &RemoteServer, ever_connected: &mut bool) -> Result<(), String> {
    let (last_seq, epoch) = {
        let s = link.state.lock().unwrap();
        (s.last_seq, s.epoch.clone())
    };
    let hello = ClientMsg::Hello { token: server.token.clone(), protocol: PROTOCOL_VERSION, last_seq, epoch };
    let (first, ws) = open(&server.host, server.port, &hello).await?;
    let ServerMsg::Welcome { name, version, home, epoch, seq, resumed } = first else {
        return Err(tr("Unexpected answer from the server.", "Respuesta inesperada del servidor."));
    };
    let resync = *ever_connected && !resumed;
    *ever_connected = true;

    let (tx, mut rx) = mpsc::unbounded_channel::<Message>();
    {
        let mut s = link.state.lock().unwrap();
        s.info = Some(ServerInfo { name: name.clone(), version, home });
        s.epoch = Some(epoch);
        if !resumed {
            s.last_seq = Some(seq);
        }
        s.tx = Some(tx);
        s.state = "connected";
        s.error = None;
    }
    if name != server.name {
        let _ = app.state::<Store>().write(|d| {
            if let Some(s) = d.remote_servers.iter_mut().find(|s| s.id == server.id) {
                s.name = name.clone();
            }
            Ok(())
        });
    }
    let _ = link.connected.send_replace(true);
    emit_status(app, link, resync);
    if resync {
        let _ = app.emit(REMOTE_PROJECTS_CHANGED, serde_json::json!({ "serverId": link.server_id }));
    }

    let (mut sink, mut source) = ws.split();
    let mut ping = tokio::time::interval(PING_EVERY);
    ping.tick().await;
    let mut last_heard = tokio::time::Instant::now();
    loop {
        tokio::select! {
            msg = source.next() => {
                let Some(Ok(msg)) = msg else { break };
                last_heard = tokio::time::Instant::now();
                match msg {
                    Message::Text(text) => handle(app, link, &text),
                    Message::Close(_) => break,
                    _ => {}
                }
            }
            out = rx.recv() => match out {
                Some(Message::Close(_)) | None => { let _ = sink.close().await; break }
                Some(m) => if sink.send(m).await.is_err() { break },
            },
            _ = ping.tick() => {
                if last_heard.elapsed() > IDLE_LIMIT {
                    break;
                }
                if sink.send(Message::Ping(Vec::new())).await.is_err() { break }
            }
            _ = link.stop.notified() => { let _ = sink.close().await; break }
        }
    }
    Ok(())
}

fn handle(app: &AppHandle, link: &Link, text: &str) {
    let Ok(msg) = serde_json::from_str::<ServerMsg>(text) else { return };
    match msg {
        ServerMsg::Result { id, ok, value, error } => {
            if let Some(tx) = link.pending.lock().unwrap().remove(&id) {
                let _ = tx.send(if ok { Ok(value) } else { Err(error.unwrap_or_default()) });
            }
        }
        ServerMsg::Event { seq, name, payload } => {
            link.state.lock().unwrap().last_seq = Some(seq);
            let prefix = format!("{REMOTE_LABEL_PREFIX}{}-", link.server_id);
            let _ = app.emit_filter(name.as_str(), &payload, |target| match target {
                EventTarget::WebviewWindow { label } | EventTarget::Webview { label } | EventTarget::Window { label } => label.starts_with(&prefix),
                _ => false,
            });
            if name == crate::commands::projects::PROJECTS_CHANGED {
                let _ = app.emit(REMOTE_PROJECTS_CHANGED, serde_json::json!({ "serverId": link.server_id }));
            }
            if name == crate::sessions::manager::SESSION_CHANGED {
                super::notify::session_changed(app, &link.server_id, &payload);
            }
        }
        ServerMsg::Stream { stream_id, payload } => {
            let exit = payload.get("kind").and_then(Value::as_str) == Some("exit");
            let mut streams = link.streams.lock().unwrap();
            if let Some(channel) = streams.get(&stream_id) {
                let _ = channel.send(payload);
            }
            if exit {
                streams.remove(&stream_id);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::url;

    #[test]
    fn urls_bracket_ipv6_hosts() {
        assert_eq!(url("100.64.1.2", 47823), "ws://100.64.1.2:47823/");
        assert_eq!(url("mac-mini.tail1234.ts.net", 1), "ws://mac-mini.tail1234.ts.net:1/");
        assert_eq!(url("fd7a:115c:a1e0::1", 2), "ws://[fd7a:115c:a1e0::1]:2/");
    }
}
