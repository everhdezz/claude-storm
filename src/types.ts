import type { LanguagePref } from "./i18n";

/** Shared domain types mirroring the Rust models (camelCase over the wire). */

export type Framework =
  | "next"
  | "nuxt"
  | "svelte"
  | "astro"
  | "angular"
  | "vue"
  | "solid"
  | "gatsby"
  | "nest"
  | "vite"
  | "react"
  | "expo"
  | "node"
  | "deno"
  | "laravel"
  | "symfony"
  | "php"
  | "django"
  | "flask"
  | "fastapi"
  | "python"
  | "rails"
  | "phoenix"
  | "go"
  | "rust"
  | "flutter"
  | "dotnet"
  | "spring"
  | "java"
  | "godot"
  | "generic";

export interface RepoCommand {
  id: string;
  label: string;
  command: string;
  longRunning: boolean;
}

export interface Repo {
  id: string;
  name: string;
  path: string;
  framework: Framework;
  packageManager: string | null;
  port: number | null;
  commands: RepoCommand[];
}

export interface Project {
  id: string;
  name: string;
  createdAt: string;
  lastOpenedAt: string | null;
  repos: Repo[];
  accountId: string | null;
  color: string | null;
  layout: LayoutItem[];
  uiState: unknown;
  /** Queued plans that may run at once. */
  maxParallel: number;
  worktreePolicy: WorktreePolicy;
}

/** Whether queued plans may get git worktrees. */
export type WorktreePolicy = "auto" | "never" | "always";
export type PlanStatus = "queued" | "running" | "needsYou" | "review" | "done" | "failed" | "cancelled";
export type PlanPlace = "auto" | "main" | "worktree";
export type PlanContext = "auto" | "clean" | "conversation";
export type PlanAction = "start" | "cancel" | "retry" | "done" | "integrate" | "verify" | "remove";

/** A command that proves a plan works; the ones Claude proposes only run once confirmed. */
export interface PlanCheck {
  repoId: string;
  command: string;
  confirmed: boolean;
}

/** An approved plan in the project's queue (its Markdown is read apart, see `planText`). */
export interface PlanTask {
  id: string;
  projectId: string;
  title: string;
  /** Chat that made the plan, and the one that runs it. */
  originSessionId: string;
  sessionId: string | null;
  repoIds: string[];
  files: { repoId: string; path: string }[];
  model: string | null;
  permissionMode: string;
  placeChoice: PlanPlace;
  /** Where it ended up working, and why. */
  place: PlanPlace | null;
  placeReason: string | null;
  contextChoice: PlanContext;
  needsConversation: boolean;
  brief: string | null;
  checks: PlanCheck[];
  /** Plan that must be done first. */
  after: string | null;
  status: PlanStatus;
  phase: "checking" | "merging" | null;
  /** Why it is still in the queue. */
  waiting: string | null;
  /** Why it stopped or needs a review. */
  note: string | null;
  createdAt: string;
  startedAt: string | null;
  finishedAt: string | null;
}

export interface PlanQueue {
  projectId: string;
  paused: boolean;
  plans: PlanTask[];
}

export type LayoutItem =
  | { kind: "repo"; repoId: string }
  | { kind: "group"; id: string; name: string; collapsed: boolean; repoIds: string[] };

export interface ProjectSummary {
  id: string;
  name: string;
  repoCount: number;
  rootHint: string | null;
  createdAt: string;
  lastOpenedAt: string | null;
  isOpen: boolean;
}

export interface Detection {
  framework: Framework;
  packageManager: string | null;
  port: number | null;
  commands: RepoCommand[];
}

export interface RepoCandidate {
  name: string;
  path: string;
  alreadyAdded: boolean;
  detection: Detection;
}

export interface RepoPatch {
  name: string;
  port: number | null;
  commands: RepoCommand[];
}

export interface GitStatus {
  branch: string | null;
  ahead: number;
  behind: number;
  staged: number;
  modified: number;
  untracked: number;
  conflicted: number;
  insertions: number;
  deletions: number;
}

export interface BranchInfo {
  name: string;
  remote: boolean;
  current: boolean;
  upstream: string | null;
  ahead: number;
  behind: number;
  worktree: string | null;
  committedAt: number | null;
}

export interface BranchList {
  current: string | null;
  recent: string[];
  branches: BranchInfo[];
}

export interface SessionFolder {
  repoId: string;
  repoName: string;
  path: string;
  exists: boolean;
}

export type ProcessStatus = "running" | "stopping" | "stopped" | "exited" | "failed";

export interface ProcessInfo {
  id: string;
  projectId: string;
  repoId: string;
  commandId: string;
  label: string;
  command: string;
  cwd: string;
  sessionId: string | null;
  /** Session whose Claude started it through MCP; null when the user did. */
  startedBy: string | null;
  longRunning: boolean;
  status: ProcessStatus;
  pid: number | null;
  port: number | null;
  ready: boolean;
  exitCode: number | null;
  startedAt: string;
}

export interface LogLine {
  seq: number;
  stream: "stdout" | "stderr" | "system";
  text: string;
}

export interface LogEvent {
  processId: string;
  repoId: string;
  line: LogLine;
}

export type SessionStatus = "idle" | "queued" | "working" | "waiting" | "done" | "error" | "interrupted";
/** "consult": read-only until Claude is asked to change code; then it becomes direct or isolated. */
export type SessionMode = "direct" | "isolated" | "consult";

export interface Session {
  id: string;
  projectId: string;
  title: string;
  description: string | null;
  profileId: string | null;
  /** Claude account the chat runs with, fixed at creation; null only for chats from before 0.6.6. */
  accountId: string | null;
  model: string | null;
  permissionMode: string;
  repoIds: string[];
  mode: SessionMode;
  branch: string | null;
  status: SessionStatus;
  claudeSessionId: string;
  hasConversation: boolean;
  createdAt: string;
  lastActivityAt: string;
  summary: string | null;
  filesTouched: string[];
  archived: boolean;
  lastError: string | null;
  baseBranches: Record<string, string>;
  lastModel: string | null;
  /** Messages sent while Claude was working; they go out together when the turn ends. */
  pending: PendingMessage[];
  /** Permission prompts and questions Claude is waiting on. */
  approvals: ApprovalRequest[];
  /** What the user allowed "always" in this session: a tool name, `Bash:<command>`, or `*` for everything. */
  allowedTools: string[];
  /** Tokens used by every turn so far: prompt tokens (cache included) and output tokens. */
  inputTokens: number;
  outputTokens: number;
  /** Background work (shell commands, subagents, monitors) Claude Code is still waiting on. */
  backgroundTasks: string[];
  /** Queued plan this chat runs. */
  planId: string | null;
}

export interface ApprovalRequest {
  id: string;
  toolName: string;
  input: Record<string, unknown>;
  at: string;
}

export interface ApprovalDecision {
  allow: boolean;
  always?: boolean;
  /** Allow every tool and command for the rest of the session. */
  all?: boolean;
  /** AskUserQuestion: question text → chosen label(s), comma-separated for multi-select. */
  answers?: Record<string, string>;
  message?: string;
  /** For a plan: leave it in the project's queue for another chat to run. */
  queue?: boolean;
}

export interface PendingMessage {
  id: string;
  text: string;
  prompt: string;
  model: string | null;
  attachments: string[];
  at: string;
  /** The chat that sent it; missing when the user wrote it. */
  from?: ChatSender | null;
}

/** Another chat of the project that wrote a message. */
export interface ChatSender {
  sessionId: string;
  title: string;
}

export type ChatItem =
  | { kind: "prompt"; text: string; model: string | null; account?: string | null; attachments?: string[]; at: string; from?: ChatSender | null }
  | { kind: "text"; text: string }
  | { kind: "toolUse"; id: string; name: string; input: Record<string, unknown> }
  | { kind: "toolResult"; toolUseId: string; content: string; isError: boolean }
  | { kind: "result"; ok: boolean; text: string; costUsd: number | null; durationMs: number | null; turns: number | null; inputTokens?: number | null; outputTokens?: number | null; at?: string | null }
  | { kind: "notice"; level: "info" | "warn" | "error"; text: string }
  | { kind: "plan"; planId: string; title: string };

export interface NewSessionInput {
  title: string;
  description?: string | null;
  repoIds: string[];
  model?: string | null;
  permissionMode?: string;
  mode: SessionMode;
  /** The project's account when null. */
  accountId?: string | null;
}

export interface RepoDiff {
  repoId: string;
  repoName: string;
  base: string;
  diff: string;
}

export type WorktreeCleanup = "keep" | "removeWorktree" | "removeWorktreeAndBranch";

export type AccountKind = "profile" | "apiKey" | "systemLogin";

export interface ClaudeAccount {
  id: string;
  alias: string;
  kind: AccountKind;
  tokenHint: string | null;
  defaultModel: string | null;
  createdAt: string;
  loginEmail: string | null;
  needsLogin: boolean;
}

export interface LoginProgress {
  loginId: string;
  accountId: string;
  stage: "browser" | "codeInvalid" | "authorized" | "failed" | "timeout";
  url: string | null;
  manualUrl: string | null;
  message: string | null;
  details: string | null;
}

export interface ProfileCheck {
  loggedIn: boolean;
  authMethod: string | null;
  email: string | null;
  subscription: string | null;
  replyOk: boolean | null;
  details: string;
}

export interface CatalogModel {
  id: string;
  label: string;
  description: string;
  enabled: boolean;
}

export interface AppSettings {
  accounts: ClaudeAccount[];
  catalog: CatalogModel[];
  catalogUpdatedAt: string | null;
  defaultModel: string | null;
  maxParallelSessions: number;
  editor: string;
  notifications: NotificationMode;
  language: LanguagePref;
}

export type NotificationMode = "background" | "always" | "off";
