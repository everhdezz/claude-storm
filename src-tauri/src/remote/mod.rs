//! Server mode and remote clients.
//!
//! A machine in server mode runs a WebSocket gateway (`server`) that exposes the same commands and
//! events the local windows use. Another ClaudeStorm connects to it through `client::RemoteHub`
//! and shows those projects in windows labelled `remote-<serverId>-<projectId>`. Meant to run over
//! Tailscale, which already encrypts and authenticates the network; the gateway adds a per-client
//! token on top and refuses peers outside loopback and Tailscale's address ranges.

pub mod client;
pub mod dispatch;
pub mod notify;
pub mod server;

use std::net::IpAddr;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Version of the wire protocol; both sides must speak the same one.
pub const PROTOCOL_VERSION: u32 = 1;

/// Prefix of the windows that show a remote server's project.
pub const REMOTE_LABEL_PREFIX: &str = "remote-";

/// Largest WebSocket message (attachments travel as base64 inside JSON).
pub const MAX_MESSAGE_BYTES: usize = 160 * 1024 * 1024;

/// Messages a client sends.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum ClientMsg {
    /// First message of a session: authenticates and asks to resume after `last_seq`.
    Hello { token: String, protocol: u32, last_seq: Option<u64>, epoch: Option<String> },
    /// First message of a pairing connection: trades a one-time code for a token.
    Pair { code: String, client_name: String },
    Call { id: u64, cmd: String, #[serde(default)] args: Value },
}

/// Messages the server sends.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum ServerMsg {
    Welcome { name: String, version: String, home: String, epoch: String, seq: u64, resumed: bool },
    Paired { token: String, name: String },
    Error { message: String },
    Result { id: u64, ok: bool, #[serde(default)] value: Value, #[serde(default)] error: Option<String> },
    Event { seq: u64, name: String, payload: Value },
    Stream { stream_id: String, payload: Value },
}

/// Whether a peer may talk to the gateway: this machine or a Tailscale address
/// (100.64.0.0/10 and fd7a:115c:a1e0::/48).
pub fn allowed_peer(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let o = v4.octets();
            v4.is_loopback() || (o[0] == 100 && (o[1] & 0xC0) == 64)
        }
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return allowed_peer(IpAddr::V4(v4));
            }
            let s = v6.segments();
            v6.is_loopback() || (s[0] == 0xfd7a && s[1] == 0x115c && s[2] == 0xa1e0)
        }
    }
}

/// Compares two secrets without stopping at the first different byte.
pub fn same_secret(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Label of the window that shows a remote server's project.
pub fn remote_window_label(server_id: &str, project_id: &str) -> String {
    format!("{REMOTE_LABEL_PREFIX}{server_id}-{project_id}")
}

/// Name of this machine, for the welcome message and pairing.
pub fn host_name() -> String {
    std::process::Command::new("scutil")
        .args(["--get", "ComputerName"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|n| !n.is_empty())
        .or_else(|| std::env::var("HOSTNAME").ok())
        .or_else(|| {
            std::process::Command::new("hostname").output().ok().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        })
        .unwrap_or_else(|| "ClaudeStorm".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn peers_outside_tailscale_are_refused() {
        assert!(allowed_peer("127.0.0.1".parse().unwrap()));
        assert!(allowed_peer("::1".parse().unwrap()));
        assert!(allowed_peer("100.101.102.103".parse().unwrap()));
        assert!(allowed_peer("100.64.0.1".parse().unwrap()));
        assert!(allowed_peer("100.127.255.254".parse().unwrap()));
        assert!(allowed_peer("fd7a:115c:a1e0::1234".parse().unwrap()));
        assert!(allowed_peer("::ffff:100.100.1.1".parse().unwrap()));
        assert!(!allowed_peer("100.128.0.1".parse().unwrap()));
        assert!(!allowed_peer("100.63.255.255".parse().unwrap()));
        assert!(!allowed_peer("192.168.1.20".parse().unwrap()));
        assert!(!allowed_peer("8.8.8.8".parse().unwrap()));
        assert!(!allowed_peer("fe80::1".parse().unwrap()));
    }

    #[test]
    fn secrets_compare_whole() {
        assert!(same_secret("abc", "abc"));
        assert!(!same_secret("abc", "abd"));
        assert!(!same_secret("abc", "abcd"));
    }

    #[test]
    fn labels_round_trip() {
        let label = remote_window_label("a1b2c3", "1b4e28ba-2fa1-11d2-883f-0016d3cca427");
        assert_eq!(label, "remote-a1b2c3-1b4e28ba-2fa1-11d2-883f-0016d3cca427");
    }

    #[test]
    fn messages_use_camel_case_fields() {
        let msg: ClientMsg = serde_json::from_str(r#"{"t":"hello","token":"x","protocol":1,"lastSeq":5,"epoch":"e"}"#).unwrap();
        assert!(matches!(msg, ClientMsg::Hello { last_seq: Some(5), .. }));
        let out = serde_json::to_value(ServerMsg::Stream { stream_id: "s".into(), payload: Value::Null }).unwrap();
        assert_eq!(out["t"], "stream");
        assert_eq!(out["streamId"], "s");
    }
}
