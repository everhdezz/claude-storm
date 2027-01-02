use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// Root document persisted in the app data dir.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AppData {
    #[serde(default = "default_version")]
    pub version: u32,
    #[serde(default)]
    pub projects: Vec<Project>,
    #[serde(default)]
    pub jira: Option<JiraSettings>,
    #[serde(default)]
    pub sessions: Vec<Session>,
    /// Approved plans waiting for (or being run by) their own chat, in queue order.
    #[serde(default)]
    pub plans: Vec<PlanTask>,
    #[serde(default)]
    pub accounts: Vec<ClaudeAccount>,
    #[serde(default)]
    pub settings: AppSettings,
    /// Server mode: this machine runs the work and other ClaudeStorm apps connect to it.
    #[serde(default)]
    pub server: ServerSettings,
    /// Client side: other machines (in server mode) this app shows projects from.
    #[serde(default)]
    pub remote_servers: Vec<RemoteServer>,
    /// MCP server for assistants outside the app (see `mcp::control`).
    #[serde(default)]
    pub control: ControlSettings,
}

/// Port of the control MCP unless changed.
pub const DEFAULT_CONTROL_PORT: u16 = 47824;

/// Settings of the control MCP, only ever read on this machine (never sent to a remote client).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ControlSettings {
    pub enabled: bool,
    pub port: u16,
    /// Bearer token assistants must send; created when the server is first turned on.
    pub token: Option<String>,
}

impl Default for ControlSettings {
    fn default() -> Self {
        Self { enabled: false, port: DEFAULT_CONTROL_PORT, token: None }
    }
}

/// Port the gateway listens on unless changed.
pub const DEFAULT_SERVER_PORT: u16 = 47823;

fn default_server_port() -> u16 {
    DEFAULT_SERVER_PORT
}

/// Server mode settings, only ever read on this machine (never sent to a remote client).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerSettings {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_server_port")]
    pub port: u16,
    /// Name clients show for this machine; the hostname when empty.
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub clients: Vec<PairedClient>,
}

impl Default for ServerSettings {
    fn default() -> Self {
        Self { enabled: false, port: DEFAULT_SERVER_PORT, name: None, clients: Vec::new() }
    }
}

/// A client allowed to connect, identified by the token it received when pairing.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairedClient {
    pub id: String,
    pub name: String,
    pub token: String,
    pub created_at: DateTime<Utc>,
    #[serde(default)]
    pub last_seen: Option<DateTime<Utc>>,
}

/// A machine in server mode this app connects to.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteServer {
    /// Local id (letters and digits only, used in window labels).
    pub id: String,
    pub name: String,
    pub host: String,
    pub port: u16,
    pub token: String,
}

/// Global preferences.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSettings {
    #[serde(default = "default_max_parallel")]
    pub max_parallel_sessions: usize,
    #[serde(default = "crate::usage::models::fallback_catalog")]
    pub model_catalog: Vec<crate::usage::models::CatalogModel>,
    #[serde(default)]
    pub catalog_updated_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub disabled_models: Vec<String>,
    #[serde(default)]
    pub default_model: Option<String>,
    /// App (macOS) or command used by "Abrir en editor"; empty means WebStorm.
    #[serde(default)]
    pub editor: Option<String>,
    /// When to notify that a session finished: "background" (default), "always" or "off".
    #[serde(default)]
    pub notifications: Option<String>,
    /// UI language: "auto" (follow the OS, default) or a supported code such as "en" or "es".
    #[serde(default)]
    pub language: Option<String>,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            max_parallel_sessions: default_max_parallel(),
            model_catalog: crate::usage::models::fallback_catalog(),
            catalog_updated_at: None,
            disabled_models: Vec::new(),
            default_model: None,
            editor: None,
            notifications: None,
            language: None,
        }
    }
}

/// How a Claude account authenticates.
///
/// `Profile` accounts are isolated Claude Code config dirs where Claude Code itself performs and
/// stores the login; claude-storm never touches those credentials. `OauthToken` only exists to migrate
/// data from older versions and is converted to `Profile` on load.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum AccountKind {
    Profile,
    ApiKey,
    SystemLogin,
    OauthToken,
}

/// A Claude account usable by projects (global to the app).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClaudeAccount {
    pub id: String,
    pub alias: String,
    pub kind: AccountKind,
    #[serde(default)]
    pub token_hint: Option<String>,
    #[serde(default)]
    pub default_model: Option<String>,
    pub created_at: DateTime<Utc>,
    #[serde(default)]
    pub login_email: Option<String>,
    #[serde(default)]
    pub needs_login: bool,
}

fn default_max_parallel() -> usize {
    3
}

/// Lifecycle of a Claude session as shown on its card.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum SessionStatus {
    Idle,
    Queued,
    Working,
    Waiting,
    Done,
    Error,
    Interrupted,
}

/// Whether the session edits the repos in place or inside its own git worktrees.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum SessionMode {
    Direct,
    Isolated,
    /// Read-only until Claude is asked to change code: then the session becomes direct or isolated
    /// (asking the user when other work in the same repos could get in the way).
    Consult,
}

/// A parallel Claude Code conversation inside a project; its history lives in its own file.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Session {
    pub id: String,
    pub project_id: String,
    pub title: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub profile_id: Option<String>,
    /// Claude account the chat runs with, fixed when it is created (switching accounts mid-conversation
    /// breaks `--resume`). None only for chats made before 0.6.6: they take one on their next message.
    #[serde(default)]
    pub account_id: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    pub permission_mode: String,
    pub repo_ids: Vec<String>,
    pub mode: SessionMode,
    #[serde(default)]
    pub branch: Option<String>,
    pub status: SessionStatus,
    pub claude_session_id: String,
    #[serde(default)]
    pub has_conversation: bool,
    pub created_at: DateTime<Utc>,
    pub last_activity_at: DateTime<Utc>,
    #[serde(default)]
    pub summary: Option<String>,
    #[serde(default)]
    pub files_touched: Vec<String>,
    #[serde(default)]
    pub archived: bool,
    #[serde(default)]
    pub last_error: Option<String>,
    #[serde(default)]
    pub base_branches: std::collections::HashMap<String, String>,
    #[serde(default)]
    pub last_model: Option<String>,
    /// Messages sent while Claude was working; they go out together when the turn ends.
    #[serde(default)]
    pub pending: Vec<PendingMessage>,
    /// Permission prompts and questions Claude is waiting on right now.
    #[serde(default)]
    pub approvals: Vec<ApprovalRequest>,
    /// What the user allowed "always" in this session (a tool name, or `Bash:<command>`).
    #[serde(default)]
    pub allowed_tools: Vec<String>,
    /// Scratch folder Claude works in when the session started without repos; it stays the working
    /// directory (so `--resume` finds the conversation) and repos attached later are added beside it.
    #[serde(default)]
    pub workspace: Option<String>,
    /// Tokens used by every turn so far: prompt tokens (cache included) and output tokens.
    #[serde(default)]
    pub input_tokens: u64,
    #[serde(default)]
    pub output_tokens: u64,
    /// Background work (bash, subagents, monitors) Claude Code is still waiting on in this turn.
    #[serde(default)]
    pub background_tasks: Vec<String>,
    /// The user approved this chat's plan: it is implemented as the next turn. Kept on disk so the
    /// approval outlives a turn that ends badly or a restart.
    #[serde(default)]
    pub implement_next: bool,
    /// Queued plan this chat runs (see `sessions::plans`).
    #[serde(default)]
    pub plan_id: Option<String>,
    /// Claude conversation the first turn continues from, as a fork.
    #[serde(default)]
    pub fork_from: Option<String>,
}

/// Lifecycle of a queued plan.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum PlanStatus {
    Queued,
    /// Its chat is working, or its result is being tested and merged (see `phase`).
    Running,
    /// Stopped half way: it keeps its repos until the user acts.
    NeedsYou,
    /// Finished, but nothing proves it works or it could not be merged by itself.
    Review,
    Done,
    Failed,
    Cancelled,
}

/// What happens to a running plan once Claude reports it finished.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum PlanPhase {
    Checking,
    /// Tests passed; waiting for the main checkout to be free to merge.
    Merging,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub enum PlaceChoice {
    #[default]
    Auto,
    Main,
    Worktree,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub enum ContextChoice {
    #[default]
    Auto,
    Clean,
    Conversation,
}

/// Whether a project's plans may get git worktrees.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub enum WorktreePolicy {
    #[default]
    Auto,
    Never,
    Always,
}

/// A file a plan expects to change.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub struct PlanFile {
    pub repo_id: String,
    pub path: String,
}

/// A command that proves a plan works. Claude may propose it, but only the user confirms it.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PlanCheck {
    pub repo_id: String,
    pub command: String,
    #[serde(default)]
    pub confirmed: bool,
}

/// State of a repo's main checkout (git trees) around a plan that edits it, to tell its changes apart.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PlanSnapshot {
    pub start: String,
    #[serde(default)]
    pub end: Option<String>,
}

/// What a plan goes back to when a message to it changes nothing (the user only asked something).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PlanResume {
    /// `Running`: it had already reported the work finished.
    pub status: PlanStatus,
    #[serde(default)]
    pub note: Option<String>,
    #[serde(default)]
    pub finished_at: Option<DateTime<Utc>>,
}

/// An approved plan in a project's queue. Its Markdown lives in `plans/<id>.md`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanTask {
    pub id: String,
    pub project_id: String,
    pub title: String,
    /// Chat that made the plan, and the one that runs it.
    pub origin_session_id: String,
    #[serde(default)]
    pub session_id: Option<String>,
    pub repo_ids: Vec<String>,
    #[serde(default)]
    pub files: Vec<PlanFile>,
    #[serde(default)]
    pub account_id: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    pub permission_mode: String,
    #[serde(default)]
    pub place_choice: PlaceChoice,
    /// Where it ended up working, and why.
    #[serde(default)]
    pub place: Option<PlaceChoice>,
    #[serde(default)]
    pub place_reason: Option<String>,
    #[serde(default)]
    pub context_choice: ContextChoice,
    /// The planning chat says the plan is not enough without its conversation.
    #[serde(default)]
    pub needs_conversation: bool,
    /// What the planning chat knows and the plan does not say.
    #[serde(default)]
    pub brief: Option<String>,
    #[serde(default)]
    pub checks: Vec<PlanCheck>,
    /// Plan that must be done before this one starts.
    #[serde(default)]
    pub after: Option<String>,
    #[serde(default)]
    pub base_commits: std::collections::HashMap<String, String>,
    #[serde(default)]
    pub snapshots: std::collections::HashMap<String, PlanSnapshot>,
    pub status: PlanStatus,
    #[serde(default)]
    pub phase: Option<PlanPhase>,
    /// The planning chat finished handing it over.
    #[serde(default)]
    pub ready: bool,
    /// Started by hand: ignores the project's limit (not other work in its repos).
    #[serde(default)]
    pub forced: bool,
    /// Its chat reported the work finished in the current turn.
    #[serde(default)]
    pub reported_done: bool,
    /// How it was before the current turn, until that turn edits something.
    #[serde(default)]
    pub resumed_from: Option<PlanResume>,
    /// Snapshots of its previous work while a message may reopen it, until something is edited.
    #[serde(default)]
    pub previous_snapshots: std::collections::HashMap<String, PlanSnapshot>,
    /// Times its chat was asked to fix failing tests or merge conflicts.
    #[serde(default)]
    pub fix_attempts: u8,
    /// Why it is still in the queue.
    #[serde(default)]
    pub waiting: Option<String>,
    /// Why it stopped or needs a review.
    #[serde(default)]
    pub note: Option<String>,
    pub created_at: DateTime<Utc>,
    #[serde(default)]
    pub started_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub finished_at: Option<DateTime<Utc>>,
}

impl PlanTask {
    /// Still to run or to be settled by the user.
    pub fn is_open(&self) -> bool {
        !matches!(self.status, PlanStatus::Done | PlanStatus::Cancelled)
    }
}

/// Something Claude Code needs the user to decide: a tool permission or an AskUserQuestion.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ApprovalRequest {
    pub id: String,
    pub tool_name: String,
    pub input: serde_json::Value,
    pub at: DateTime<Utc>,
}

/// A message waiting for the current turn to finish (like Claude Code's queued input).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PendingMessage {
    pub id: String,
    /// What the user typed, shown in the chat.
    pub text: String,
    /// Text sent to Claude (includes the list of attached files).
    pub prompt: String,
    pub model: Option<String>,
    #[serde(default)]
    pub attachments: Vec<String>,
    pub at: DateTime<Utc>,
    /// The chat that sent it; None when the user wrote it.
    #[serde(default)]
    pub from: Option<ChatSender>,
}

/// Another chat of the project that wrote a message.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ChatSender {
    pub session_id: String,
    pub title: String,
}

fn default_version() -> u32 {
    1
}

/// A named group of repositories opened together in its own window.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Project {
    pub id: String,
    pub name: String,
    pub created_at: DateTime<Utc>,
    pub last_opened_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub repos: Vec<Repo>,
    #[serde(default)]
    pub account_id: Option<String>,
    #[serde(default)]
    pub color: Option<String>,
    #[serde(default)]
    pub layout: Vec<LayoutItem>,
    #[serde(default)]
    pub ui_state: Option<serde_json::Value>,
    /// Plans of this project that may run at once (the global limit still applies).
    #[serde(default = "default_max_plans")]
    pub max_parallel: usize,
    #[serde(default)]
    pub queue_paused: bool,
    #[serde(default)]
    pub worktree_policy: WorktreePolicy,
}

pub fn default_max_plans() -> usize {
    2
}

/// Top-level entry of a project's repo tree: a loose repo or a one-level group of repos.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum LayoutItem {
    #[serde(rename_all = "camelCase")]
    Repo { repo_id: String },
    #[serde(rename_all = "camelCase")]
    Group { id: String, name: String, #[serde(default)] collapsed: bool, repo_ids: Vec<String> },
}

impl Project {
    /// Layout with unknown or duplicated repos removed and new repos appended at the end.
    pub fn normalized_layout(&self) -> Vec<LayoutItem> {
        let known: std::collections::HashSet<&str> = self.repos.iter().map(|r| r.id.as_str()).collect();
        let mut seen = std::collections::HashSet::new();
        let mut out = Vec::new();
        for item in &self.layout {
            match item {
                LayoutItem::Repo { repo_id } => {
                    if known.contains(repo_id.as_str()) && seen.insert(repo_id.clone()) {
                        out.push(item.clone());
                    }
                }
                LayoutItem::Group { id, name, collapsed, repo_ids } => {
                    let ids: Vec<String> =
                        repo_ids.iter().filter(|r| known.contains(r.as_str()) && seen.insert((*r).clone())).cloned().collect();
                    out.push(LayoutItem::Group { id: id.clone(), name: name.clone(), collapsed: *collapsed, repo_ids: ids });
                }
            }
        }
        for repo in &self.repos {
            if seen.insert(repo.id.clone()) {
                out.push(LayoutItem::Repo { repo_id: repo.id.clone() });
            }
        }
        out
    }
}

/// A git repository registered in a project.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Repo {
    pub id: String,
    pub name: String,
    pub path: String,
    pub framework: Framework,
    pub package_manager: Option<String>,
    pub port: Option<u16>,
    #[serde(default)]
    pub commands: Vec<RepoCommand>,
}

/// Frameworks claude-storm knows how to preconfigure.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Framework {
    Next,
    Nuxt,
    Svelte,
    Astro,
    Angular,
    Vue,
    Solid,
    Gatsby,
    Nest,
    Vite,
    React,
    Expo,
    Node,
    Deno,
    Laravel,
    Symfony,
    Php,
    Django,
    Flask,
    Fastapi,
    Python,
    Rails,
    Phoenix,
    Go,
    Rust,
    Flutter,
    Dotnet,
    Spring,
    Java,
    Godot,
    Generic,
}

/// An editable shell command attached to a repo.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepoCommand {
    pub id: String,
    pub label: String,
    pub command: String,
    pub long_running: bool,
}

/// Non-secret Jira settings; the API token lives in the OS keychain.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JiraSettings {
    pub site_url: String,
    pub email: String,
}

/// Lightweight project row used by the welcome window.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectSummary {
    pub id: String,
    pub name: String,
    pub repo_count: usize,
    pub root_hint: Option<String>,
    pub created_at: DateTime<Utc>,
    pub last_opened_at: Option<DateTime<Utc>>,
    pub is_open: bool,
}

/// Returns the deepest directory shared by every repo path, used as a subtitle.
pub fn common_root(paths: &[&str]) -> Option<String> {
    let first = std::path::Path::new(paths.first()?);
    let mut root = if paths.len() == 1 { first.to_path_buf() } else { first.parent()?.to_path_buf() };
    while !paths.iter().all(|p| std::path::Path::new(p).starts_with(&root)) {
        root = root.parent()?.to_path_buf();
    }
    let text = root.to_string_lossy().to_string();
    (!text.is_empty() && text != "/").then_some(text)
}

/// Generates a new random identifier.
pub fn new_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

#[cfg(test)]
mod tests {
    use super::common_root;

    #[test]
    fn common_root_of_siblings_is_parent() {
        let paths = ["/www/acme/api", "/www/acme/web"];
        assert_eq!(common_root(&paths).as_deref(), Some("/www/acme"));
    }

    #[test]
    fn common_root_of_single_repo_is_itself() {
        assert_eq!(common_root(&["/www/acme/api"]).as_deref(), Some("/www/acme/api"));
    }

    #[test]
    fn layout_drops_unknown_and_appends_new_repos() {
        use super::{Framework, LayoutItem, Project, Repo};
        let repo = |id: &str| Repo {
            id: id.into(),
            name: id.into(),
            path: format!("/{id}"),
            framework: Framework::Generic,
            package_manager: None,
            port: None,
            commands: vec![],
        };
        let project = Project {
            id: "p".into(),
            name: "p".into(),
            created_at: chrono::Utc::now(),
            last_opened_at: None,
            repos: vec![repo("a"), repo("b"), repo("c")],
            account_id: None,
            color: None,
            layout: vec![
                LayoutItem::Group { id: "g".into(), name: "G".into(), collapsed: false, repo_ids: vec!["b".into(), "gone".into()] },
                LayoutItem::Repo { repo_id: "b".into() },
                LayoutItem::Repo { repo_id: "a".into() },
            ],
            ui_state: None,
            max_parallel: 2,
            queue_paused: false,
            worktree_policy: Default::default(),
        };
        assert_eq!(
            project.normalized_layout(),
            vec![
                LayoutItem::Group { id: "g".into(), name: "G".into(), collapsed: false, repo_ids: vec!["b".into()] },
                LayoutItem::Repo { repo_id: "a".into() },
                LayoutItem::Repo { repo_id: "c".into() },
            ]
        );
    }

    #[test]
    fn common_root_of_unrelated_paths_is_none() {
        assert_eq!(common_root(&["/a/x", "/b/y"]), None);
        assert_eq!(common_root(&[]), None);
    }
}
