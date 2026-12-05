//! WebSocket gateway of server mode.
//!
//! Every backend event goes through `Gateway::publish`, which numbers it and keeps the last
//! `BUFFER_EVENTS` in memory. A client that reconnects says which number it saw last and receives
//! what it missed; when that is no longer in the buffer (or this app restarted, changing `epoch`)
//! the welcome says `resumed: false` and the client reloads everything.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use chrono::Utc;
use futures_util::{SinkExt, StreamExt};
use serde::Serialize;
use serde_json::Value;
use tauri::{AppHandle, Manager};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, Notify};
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::tungstenite::Message;

use super::{allowed_peer, same_secret, ClientMsg, ServerMsg, MAX_MESSAGE_BYTES, PROTOCOL_VERSION};
use crate::error::{AppError, AppResult};
use crate::models::{new_id, PairedClient};
use crate::store::Store;

/// Events kept for clients that reconnect.
const BUFFER_EVENTS: usize = 5000;
/// How long a pairing code works.
const PAIRING_TTL: Duration = Duration::from_secs(300);
/// Wrong codes allowed before the current one is thrown away.
const PAIRING_ATTEMPTS: u32 = 5;
/// The first message must arrive within this time.
const HELLO_TIMEOUT: Duration = Duration::from_secs(10);
/// How often the server pings each client (keeps NAT and Tailscale paths alive).
const PING_EVERY: Duration = Duration::from_secs(20);

/// A connected client, as the gateway sees it.
struct Conn {
    client_id: String,
    tx: mpsc::UnboundedSender<Message>,
    kill: Arc<Notify>,
}

struct Inner {
    /// Gateway listening (events are only numbered and buffered while it is).
    enabled: bool,
    /// Changes whenever the gateway (re)starts, so clients know their `seq` no longer applies.
    epoch: String,
    seq: u64,
    buffer: VecDeque<(u64, String)>,
    conns: HashMap<u64, Conn>,
    next_conn: u64,
    port: u16,
    error: Option<String>,
}

struct Pairing {
    code: String,
    expires: Instant,
    attempts: u32,
}

/// State of server mode, managed by Tauri.
pub struct Gateway {
    inner: Mutex<Inner>,
    pairing: Mutex<Option<Pairing>>,
    task: Mutex<Option<tauri::async_runtime::JoinHandle<()>>>,
}

impl Default for Gateway {
    fn default() -> Self {
        Self {
            inner: Mutex::new(Inner {
                enabled: false,
                epoch: new_id(),
                seq: 0,
                buffer: VecDeque::new(),
                conns: HashMap::new(),
                next_conn: 1,
                port: 0,
                error: None,
            }),
            pairing: Mutex::new(None),
            task: Mutex::new(None),
        }
    }
}

/// What the settings screen shows about server mode.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GatewayStatus {
    pub listening: bool,
    pub port: u16,
    pub error: Option<String>,
    /// Ids of the paired clients connected right now.
    pub connected: Vec<String>,
}

/// One live connection: what commands need to answer it (terminal output goes only to it).
pub struct ConnCtx {
    pub tx: mpsc::UnboundedSender<Message>,
    pub terminals: Mutex<Vec<String>>,
}

impl ConnCtx {
    pub fn send(&self, msg: &ServerMsg) {
        if let Ok(text) = serde_json::to_string(msg) {
            let _ = self.tx.send(Message::Text(text));
        }
    }
}

impl Gateway {
    /// Numbers an event, keeps it for reconnecting clients and sends it to every connected one.
    pub fn publish<S: Serialize + ?Sized>(&self, name: &str, payload: &S) {
        let mut inner = self.inner.lock().unwrap();
        if !inner.enabled {
            return;
        }
        let Ok(payload) = serde_json::to_value(payload) else { return };
        inner.seq += 1;
        let seq = inner.seq;
        let Ok(text) = serde_json::to_string(&ServerMsg::Event { seq, name: name.to_string(), payload }) else { return };
        for conn in inner.conns.values() {
            let _ = conn.tx.send(Message::Text(text.clone()));
        }
        inner.buffer.push_back((seq, text));
        while inner.buffer.len() > BUFFER_EVENTS {
            inner.buffer.pop_front();
        }
    }

    pub fn status(&self) -> GatewayStatus {
        let inner = self.inner.lock().unwrap();
        let mut connected: Vec<String> = inner.conns.values().map(|c| c.client_id.clone()).collect();
        connected.sort();
        connected.dedup();
        GatewayStatus { listening: inner.enabled, port: inner.port, error: inner.error.clone(), connected }
    }

    /// New one-time pairing code (6 digits, valid 5 minutes); replaces the previous one.
    pub fn new_pairing_code(&self) -> String {
        let n = u128::from_le_bytes(*uuid::Uuid::new_v4().as_bytes()) % 1_000_000;
        let code = format!("{n:06}");
        *self.pairing.lock().unwrap() = Some(Pairing { code: code.clone(), expires: Instant::now() + PAIRING_TTL, attempts: 0 });
        code
    }

    /// Accepts a pairing code once; wrong or expired codes fail.
    fn redeem(&self, code: &str) -> bool {
        let mut pairing = self.pairing.lock().unwrap();
        let Some(p) = pairing.as_mut() else { return false };
        if Instant::now() > p.expires {
            *pairing = None;
            return false;
        }
        if same_secret(p.code.as_str(), code.trim()) {
            *pairing = None;
            return true;
        }
        p.attempts += 1;
        if p.attempts >= PAIRING_ATTEMPTS {
            *pairing = None;
        }
        false
    }

    /// Registers a connection and queues its welcome plus the events it missed, atomically with
    /// respect to `publish`, so nothing is lost or duplicated in between.
    fn attach(&self, client: &PairedClient, last_seq: Option<u64>, epoch: Option<&str>, welcome: impl FnOnce(String, u64, bool) -> ServerMsg) -> (u64, mpsc::UnboundedReceiver<Message>, Arc<Notify>, mpsc::UnboundedSender<Message>) {
        let (tx, rx) = mpsc::unbounded_channel();
        let kill = Arc::new(Notify::new());
        let mut inner = self.inner.lock().unwrap();
        let resumed = can_resume(&inner, last_seq, epoch);
        let msg = welcome(inner.epoch.clone(), inner.seq, resumed);
        if let Ok(text) = serde_json::to_string(&msg) {
            let _ = tx.send(Message::Text(text));
        }
        if let (true, Some(last)) = (resumed, last_seq) {
            for (_, text) in inner.buffer.iter().filter(|(seq, _)| *seq > last) {
                let _ = tx.send(Message::Text(text.clone()));
            }
        }
        let id = inner.next_conn;
        inner.next_conn += 1;
        inner.conns.insert(id, Conn { client_id: client.id.clone(), tx: tx.clone(), kill: kill.clone() });
        (id, rx, kill, tx)
    }

    fn detach(&self, conn: u64) {
        self.inner.lock().unwrap().conns.remove(&conn);
    }

    /// Cuts every connection of a client (after revoking it).
    pub fn disconnect_client(&self, client_id: &str) {
        let inner = self.inner.lock().unwrap();
        for conn in inner.conns.values().filter(|c| c.client_id == client_id) {
            conn.kill.notify_one();
        }
    }

    fn stop_listening(&self) {
        if let Some(task) = self.task.lock().unwrap().take() {
            task.abort();
        }
        let mut inner = self.inner.lock().unwrap();
        inner.enabled = false;
        inner.buffer.clear();
        for conn in inner.conns.values() {
            conn.kill.notify_one();
        }
        inner.conns.clear();
    }
}

/// Whether a client that saw `last_seq` of `epoch` can get what it missed from the buffer.
fn can_resume(inner: &Inner, last_seq: Option<u64>, epoch: Option<&str>) -> bool {
    let (Some(last), Some(epoch)) = (last_seq, epoch) else { return false };
    if epoch != inner.epoch || last > inner.seq {
        return false;
    }
    last == inner.seq || inner.buffer.front().is_some_and(|(first, _)| *first <= last + 1)
}

/// Starts, restarts or stops the gateway to match the saved settings.
pub fn apply(app: &AppHandle) {
    let gateway = app.state::<Gateway>();
    gateway.stop_listening();
    let settings = app.state::<Store>().read(|d| d.server.clone());
    if !settings.enabled {
        return;
    }
    {
        let mut inner = gateway.inner.lock().unwrap();
        inner.enabled = true;
        inner.epoch = new_id();
        inner.seq = 0;
        inner.port = settings.port;
        inner.error = None;
    }
    let handle = app.clone();
    let task = tauri::async_runtime::spawn(async move {
        let listener = match TcpListener::bind(("0.0.0.0", settings.port)).await {
            Ok(l) => l,
            Err(err) => {
                eprintln!("[server] cannot listen on port {}: {err}", settings.port);
                let gateway = handle.state::<Gateway>();
                let mut inner = gateway.inner.lock().unwrap();
                inner.enabled = false;
                inner.error = Some(err.to_string());
                return;
            }
        };
        eprintln!("[server] listening on port {}", settings.port);
        loop {
            let Ok((stream, peer)) = listener.accept().await else { continue };
            if !allowed_peer(peer.ip()) {
                eprintln!("[server] refused {peer}: not loopback or Tailscale");
                continue;
            }
            let app = handle.clone();
            tauri::async_runtime::spawn(async move {
                if let Err(err) = serve(app, stream).await {
                    eprintln!("[server] connection from {peer} ended: {err}");
                }
            });
        }
    });
    *gateway.task.lock().unwrap() = Some(task);
}

fn ws_config() -> WebSocketConfig {
    WebSocketConfig { max_message_size: Some(MAX_MESSAGE_BYTES), max_frame_size: Some(MAX_MESSAGE_BYTES), ..Default::default() }
}

async fn serve(app: AppHandle, stream: TcpStream) -> Result<(), String> {
    let _ = stream.set_nodelay(true);
    let ws = tokio_tungstenite::accept_async_with_config(stream, Some(ws_config())).await.map_err(|e| e.to_string())?;
    let (mut sink, mut source) = ws.split();

    let first = tokio::time::timeout(HELLO_TIMEOUT, next_client_msg(&mut source))
        .await
        .map_err(|_| "no hello".to_string())?
        .ok_or_else(|| "closed before hello".to_string())?;

    let reply = |msg: ServerMsg| Message::Text(serde_json::to_string(&msg).unwrap_or_default());
    let store = app.state::<Store>();
    let (token, last_seq, epoch) = match first {
        ClientMsg::Pair { code, client_name } => {
            let gateway = app.state::<Gateway>();
            let msg = if gateway.redeem(&code) {
                match pair_client(&store, &client_name) {
                    Ok(token) => ServerMsg::Paired { token, name: server_name(&store) },
                    Err(err) => ServerMsg::Error { message: err.to_string() },
                }
            } else {
                ServerMsg::Error { message: crate::i18n::tr("The code is wrong or expired.", "El código es incorrecto o ya expiró.") }
            };
            let _ = sink.send(reply(msg)).await;
            let _ = sink.close().await;
            return Ok(());
        }
        ClientMsg::Hello { token, protocol, last_seq, epoch } => {
            if protocol != PROTOCOL_VERSION {
                let message = crate::i18n::tr(
                    "This server runs a different ClaudeStorm version; update both machines.",
                    "Este servidor tiene otra versión de ClaudeStorm; actualiza ambas máquinas.",
                );
                let _ = sink.send(reply(ServerMsg::Error { message })).await;
                return Err(format!("protocol {protocol}"));
            }
            (token, last_seq, epoch)
        }
        ClientMsg::Call { .. } => return Err("call before hello".into()),
    };

    let Some(client) = store.read(|d| d.server.clients.iter().find(|c| same_secret(&c.token, &token)).cloned()) else {
        let message = crate::i18n::tr("This device is not paired (or was removed). Pair it again.", "Este dispositivo no está emparejado (o lo quitaron). Vuelve a emparejarlo.");
        let _ = sink.send(reply(ServerMsg::Error { message })).await;
        return Err("unknown token".into());
    };
    let _ = store.write(|d| {
        if let Some(c) = d.server.clients.iter_mut().find(|c| c.id == client.id) {
            c.last_seen = Some(Utc::now());
        }
        Ok(())
    });

    let name = server_name(&store);
    let home = dirs::home_dir().map(|h| h.to_string_lossy().to_string()).unwrap_or_default();
    let gateway = app.state::<Gateway>();
    let (conn_id, mut rx, kill, tx) = gateway.attach(&client, last_seq, epoch.as_deref(), |epoch, seq, resumed| ServerMsg::Welcome {
        name,
        version: app.package_info().version.to_string(),
        home,
        epoch,
        seq,
        resumed,
    });
    eprintln!("[server] {} connected", client.name);

    let writer = tauri::async_runtime::spawn(async move {
        let mut ping = tokio::time::interval(PING_EVERY);
        ping.tick().await;
        loop {
            tokio::select! {
                msg = rx.recv() => match msg {
                    Some(msg) => if sink.send(msg).await.is_err() { break },
                    None => break,
                },
                _ = ping.tick() => if sink.send(Message::Ping(Vec::new())).await.is_err() { break },
            }
        }
        let _ = sink.close().await;
    });

    let ctx = Arc::new(ConnCtx { tx, terminals: Mutex::new(Vec::new()) });
    loop {
        let msg = tokio::select! {
            msg = source.next() => msg,
            _ = kill.notified() => break,
        };
        let Some(Ok(msg)) = msg else { break };
        let text = match msg {
            Message::Text(text) => text,
            Message::Close(_) => break,
            _ => continue,
        };
        let Ok(ClientMsg::Call { id, cmd, args }) = serde_json::from_str::<ClientMsg>(&text) else { continue };
        // Keystrokes must keep their order: run them right here instead of in their own task.
        if super::dispatch::is_ordered(&cmd) {
            let result = super::dispatch::call(&app, &ctx, &cmd, args).await;
            ctx.send(&result_msg(id, result));
            continue;
        }
        let app = app.clone();
        let ctx = ctx.clone();
        tauri::async_runtime::spawn(async move {
            let result = super::dispatch::call(&app, &ctx, &cmd, args).await;
            ctx.send(&result_msg(id, result));
        });
    }

    gateway.detach(conn_id);
    let terminals = std::mem::take(&mut *ctx.terminals.lock().unwrap());
    let manager = app.state::<crate::terminal::TerminalManager>();
    for id in terminals {
        manager.close(&id);
    }
    writer.abort();
    eprintln!("[server] {} disconnected", client.name);
    Ok(())
}

fn result_msg(id: u64, result: Result<Value, String>) -> ServerMsg {
    match result {
        Ok(value) => ServerMsg::Result { id, ok: true, value, error: None },
        Err(error) => ServerMsg::Result { id, ok: false, value: Value::Null, error: Some(error) },
    }
}

async fn next_client_msg<S>(source: &mut S) -> Option<ClientMsg>
where
    S: StreamExt<Item = Result<Message, tokio_tungstenite::tungstenite::Error>> + Unpin,
{
    while let Some(Ok(msg)) = source.next().await {
        match msg {
            Message::Text(text) => return serde_json::from_str(&text).ok(),
            Message::Close(_) => return None,
            _ => continue,
        }
    }
    None
}

/// Saves a new paired client and returns its token.
fn pair_client(store: &Store, name: &str) -> AppResult<String> {
    let token = format!("{}{}", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple());
    let name = name.trim();
    let name = if name.is_empty() { "ClaudeStorm".to_string() } else { name.chars().take(80).collect() };
    store.write(|d| {
        d.server.clients.push(PairedClient { id: new_id(), name, token: token.clone(), created_at: Utc::now(), last_seen: None });
        Ok(())
    })?;
    Ok(token)
}

/// Name this machine shows to clients.
pub fn server_name(store: &Store) -> String {
    store.read(|d| d.server.name.clone()).filter(|n| !n.trim().is_empty()).unwrap_or_else(super::host_name)
}

/// Removes a paired client and cuts its open connections.
pub fn revoke(app: &AppHandle, client_id: &str) -> AppResult<()> {
    let store = app.state::<Store>();
    store.write(|d| {
        let before = d.server.clients.len();
        d.server.clients.retain(|c| c.id != client_id);
        if d.server.clients.len() == before {
            return Err(AppError::NotFound(format!("client {client_id}")));
        }
        Ok(())
    })?;
    app.state::<Gateway>().disconnect_client(client_id);
    Ok(())
}

/// Tailscale addresses of this machine (what to type on the client), from `ifconfig`.
pub fn tailscale_addresses() -> Vec<String> {
    let Ok(out) = std::process::Command::new("ifconfig").output() else { return Vec::new() };
    let text = String::from_utf8_lossy(&out.stdout);
    let mut found: Vec<String> = text
        .split_whitespace()
        .collect::<Vec<_>>()
        .windows(2)
        .filter(|w| w[0] == "inet")
        .filter_map(|w| w[1].parse::<std::net::Ipv4Addr>().ok())
        .filter(|ip| !ip.is_loopback() && allowed_peer((*ip).into()))
        .map(|ip| ip.to_string())
        .collect();
    found.dedup();
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn client() -> PairedClient {
        PairedClient { id: "c".into(), name: "laptop".into(), token: "t".into(), created_at: Utc::now(), last_seen: None }
    }

    fn enabled() -> Gateway {
        let gateway = Gateway::default();
        gateway.inner.lock().unwrap().enabled = true;
        gateway
    }

    fn welcome(epoch: String, seq: u64, resumed: bool) -> ServerMsg {
        ServerMsg::Welcome { name: "n".into(), version: "v".into(), home: "/".into(), epoch, seq, resumed }
    }

    fn drain(rx: &mut mpsc::UnboundedReceiver<Message>) -> Vec<Value> {
        let mut out = Vec::new();
        while let Ok(Message::Text(text)) = rx.try_recv() {
            out.push(serde_json::from_str(&text).unwrap());
        }
        out
    }

    #[test]
    fn disabled_gateway_does_not_buffer() {
        let gateway = Gateway::default();
        gateway.publish("x", &1);
        assert_eq!(gateway.inner.lock().unwrap().seq, 0);
    }

    #[test]
    fn reconnecting_client_gets_what_it_missed() {
        let gateway = enabled();
        for n in 0..5 {
            gateway.publish("tick", &n);
        }
        let epoch = gateway.inner.lock().unwrap().epoch.clone();
        let (_, mut rx, _, _) = gateway.attach(&client(), Some(3), Some(&epoch), welcome);
        let msgs = drain(&mut rx);
        assert_eq!(msgs[0]["t"], "welcome");
        assert_eq!(msgs[0]["resumed"], true);
        let seqs: Vec<u64> = msgs[1..].iter().map(|m| m["seq"].as_u64().unwrap()).collect();
        assert_eq!(seqs, vec![4, 5]);

        gateway.publish("tick", &6);
        assert_eq!(drain(&mut rx)[0]["seq"], 6);
    }

    #[test]
    fn stale_or_foreign_positions_force_a_reload() {
        let gateway = enabled();
        for n in 0..(BUFFER_EVENTS + 10) {
            gateway.publish("tick", &n);
        }
        let epoch = gateway.inner.lock().unwrap().epoch.clone();
        let (_, mut rx, _, _) = gateway.attach(&client(), Some(2), Some(&epoch), welcome);
        let msgs = drain(&mut rx);
        assert_eq!(msgs.len(), 1);
        assert_eq!(msgs[0]["resumed"], false);

        let (_, mut rx, _, _) = gateway.attach(&client(), Some(2), Some("another-run"), welcome);
        assert_eq!(drain(&mut rx)[0]["resumed"], false);

        let seq = gateway.inner.lock().unwrap().seq;
        let (_, mut rx, _, _) = gateway.attach(&client(), Some(seq), Some(&epoch), welcome);
        let msgs = drain(&mut rx);
        assert_eq!((msgs.len(), msgs[0]["resumed"].as_bool()), (1, Some(true)));
    }

    #[test]
    fn pairing_codes_work_once_and_lock_after_guesses() {
        let gateway = Gateway::default();
        let code = gateway.new_pairing_code();
        assert_eq!(code.len(), 6);
        assert!(gateway.redeem(&code));
        assert!(!gateway.redeem(&code));

        let code = gateway.new_pairing_code();
        let wrong = if code == "000000" { "000001" } else { "000000" };
        for _ in 0..PAIRING_ATTEMPTS {
            assert!(!gateway.redeem(wrong));
        }
        assert!(!gateway.redeem(&code));
    }
}
