import type { ApprovalDecision, AppSettings, CatalogModel, ChatItem, ClaudeAccount, NewSessionInput, PendingMessage, RepoDiff, Session, SessionFolder, WorktreeCleanup } from "../types";
import { invoke } from "@tauri-apps/api/core";
import { call, currentServerId, errorMessage } from "./tauri";
import { defaultModelFor } from "./settings";
import { t } from "../i18n";

export const SESSION_CHANGED = "session-changed";
export const SESSION_ITEM = "session-item";
export const SESSION_DELTA = "session-delta";
export const SESSION_TOKENS = "session-tokens";
export const SESSION_DELETED = "session-deleted";

/** Claude Code permission modes, in Shift+Tab cycling order. */
export const PERMISSION_OPTIONS = [
  { value: "default", label: t("Ask permissions"), description: t("Asks before editing files or running commands"), color: "gray" },
  { value: "acceptEdits", label: t("Accept edits"), description: t("Edits files without asking; asks before commands"), color: "violet" },
  { value: "plan", label: t("Plan only"), description: t("Explores and proposes a plan without changing anything"), color: "teal" },
  { value: "auto", label: "Auto", description: t("Decides on its own and only asks for risky actions"), color: "orange" },
  { value: "bypassPermissions", label: t("No restrictions"), description: t("Never asks; use it only in trusted repos"), color: "red" },
];

/** Lists a project's sessions. */
export function listSessions(projectId: string): Promise<Session[]> {
  return call("list_sessions", { projectId });
}

/** Creates a session (isolated ones get their worktrees on the first turn that may edit). */
export function createSession(projectId: string, input: NewSessionInput): Promise<Session> {
  return call("create_session", { projectId, input });
}

/** Loads a session's stored conversation. */
export function sessionHistory(sessionId: string): Promise<ChatItem[]> {
  return call("session_history", { sessionId });
}

/** Sends a prompt, optionally overriding the model for this prompt only. */
export function sendSessionPrompt(sessionId: string, prompt: string, model?: string | null, attachments: string[] = []): Promise<Session> {
  return call("send_session_prompt", { sessionId, prompt, model: model ?? null, attachments });
}

/** Stops a working or queued session. */
export function stopSession(sessionId: string): Promise<void> {
  return call("stop_session", { sessionId });
}

/** Edits a session's title, description, model or permission mode, or forgets its "always allow" rules. */
export function updateSession(
  sessionId: string,
  patch: { title?: string; description?: string; model?: string; permissionMode?: string; clearAllowedTools?: boolean },
): Promise<Session> {
  return call("update_session", { sessionId, patch });
}

/** Duplicates a session. */
export function duplicateSession(sessionId: string): Promise<Session> {
  return call("duplicate_session", { sessionId });
}

/** Archives or restores a session. */
export function archiveSession(sessionId: string, archived: boolean, cleanup?: WorktreeCleanup): Promise<Session> {
  return call("archive_session", { sessionId, archived, cleanup: cleanup ?? null });
}

/** Archives every session that is not running; returns how many. Unused worktrees are removed. */
export function archiveIdleSessions(projectId: string): Promise<number> {
  return call("archive_idle_sessions", { projectId });
}

/** Deletes a session and its history. */
export function deleteSession(sessionId: string, cleanup?: WorktreeCleanup): Promise<void> {
  return call("delete_session", { sessionId, cleanup: cleanup ?? null });
}

/** Diff of a session's repos against their base. */
export function sessionDiff(sessionId: string): Promise<RepoDiff[]> {
  return call("session_diff", { sessionId });
}

/** Commits an isolated session's changes. */
export function sessionCommit(sessionId: string, message: string): Promise<string[]> {
  return call("session_commit", { sessionId, message });
}

/** Merges an isolated session's branch into its base branches. */
export function sessionMerge(sessionId: string): Promise<string[]> {
  return call("session_merge", { sessionId });
}

/** Removes an isolated session's worktrees. */
export function sessionRemoveWorktrees(sessionId: string, deleteBranch: boolean): Promise<void> {
  return call("session_remove_worktrees", { sessionId, deleteBranch });
}

/** True when the session already works in its own worktree (isolated ones get it when they start editing). */
export function hasWorktree(session: Session): boolean {
  return session.mode === "isolated" && session.branch !== null;
}

/** True while the session has a live or queued process. */
export function isBusy(session: Session): boolean {
  return session.status === "working" || session.status === "queued";
}

/** Label for a model id given Claude Code's catalog. */
export function modelLabel(model: string | null | undefined, catalog: CatalogModel[] = []): string {
  if (!model) return t("Default");
  return catalog.find((m) => m.id === model)?.label ?? model;
}

/** Model of a session: the one picked for the chat, else the one Claude Code reported, else the defaults. */
export function sessionModelLabel(session: Session, account: ClaudeAccount | null, settings: AppSettings): string {
  const model = session.model ?? session.lastModel ?? defaultModelFor(account, settings);
  return model ? modelLabel(model, settings.catalog) : t("Claude Code's model");
}

/** Folders a session works in: its worktrees, or the repos themselves for direct sessions. */
export function sessionFolders(sessionId: string): Promise<SessionFolder[]> {
  return call("session_folders", { sessionId });
}

/** Writes a file pasted from the clipboard to disk and returns its path, ready to attach. */
export async function savePastedFile(file: File, name = file.name): Promise<string> {
  const bytes = new Uint8Array(await file.arrayBuffer());
  if (currentServerId()) return call("save_pasted_file", { name, data: toBase64(bytes) });
  try {
    return await invoke<string>("save_pasted_file", bytes, { headers: { "x-file-name": encodeURIComponent(name) } });
  } catch (err) {
    throw new Error(errorMessage(err));
  }
}

/** Sends the queued messages now, interrupting Claude's current turn if it is working. */
export function sessionSendNow(sessionId: string): Promise<void> {
  return call("session_send_now", { sessionId });
}

/** Removes a queued message and returns it (to edit it in the composer). */
export function sessionRemovePending(sessionId: string, messageId: string): Promise<PendingMessage | null> {
  return call("session_remove_pending", { sessionId, messageId });
}

/** Answers a permission prompt or question Claude is waiting on. */
export function sessionAnswerApproval(sessionId: string, approvalId: string, decision: ApprovalDecision): Promise<void> {
  return call("session_answer_approval", { sessionId, approvalId, decision });
}

/** An attachment: a file picked in the composer (`path`) or one already sent in a chat (`sessionId` + `name`). */
/**
 * A file to view or download: a path (with the chat it was mentioned in, whose attachments hold a
 * copy when the path itself cannot be read, as on a remote server), or a name in a chat's attachments.
 */
export type AttachmentRef = { path: string; sessionId?: string | null } | { sessionId: string; name: string };

function attachmentArgs(ref: AttachmentRef) {
  // With a path, the chat resolves relative paths (from its working folder) and, on a remote server,
  // lets it read files inside that chat's folders.
  return "path" in ref ? { path: ref.path, sessionId: ref.sessionId ?? null, name: null } : { path: null, sessionId: ref.sessionId, name: ref.name };
}

/** Raw bytes of an attachment, for the viewer or (`download`, which allows larger files) to save a copy. */
export async function attachmentBytes(ref: AttachmentRef, download = false): Promise<ArrayBuffer> {
  if (!("path" in ref) || !ref.sessionId) return readAttachment(ref, download);
  const { path, sessionId } = ref;
  try {
    return await readAttachment(ref, download);
  } catch (err) {
    const name = path.split(/[\\/]/).pop();
    if (!name) throw err;
    return readAttachment({ sessionId, name }, download).catch(() => {
      throw err;
    });
  }
}

async function readAttachment(ref: AttachmentRef, download: boolean): Promise<ArrayBuffer> {
  const args = { ...attachmentArgs(ref), download };
  if (currentServerId()) return fromBase64(await call<string>("attachment_bytes", args));
  try {
    return await invoke<ArrayBuffer>("attachment_bytes", args);
  } catch (err) {
    throw new Error(errorMessage(err));
  }
}

/** Writes a downloaded file on this machine (never on the server), at a path from the save dialog. */
export async function saveDownload(path: string, bytes: ArrayBuffer): Promise<void> {
  try {
    await invoke("save_download", new Uint8Array(bytes), { headers: { "x-path": encodeURIComponent(path) } });
  } catch (err) {
    throw new Error(errorMessage(err));
  }
}

/** Full path of an attachment on disk. */
export function attachmentPath(ref: AttachmentRef): Promise<string> {
  return call("attachment_path_of", attachmentArgs(ref));
}

/** Base64 of some bytes (binary payloads travel to remote servers inside JSON). */
function toBase64(bytes: Uint8Array): string {
  let binary = "";
  for (let i = 0; i < bytes.length; i += 0x8000) binary += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  return btoa(binary);
}

function fromBase64(text: string): ArrayBuffer {
  const binary = atob(text);
  const bytes = new Uint8Array(binary.length);
  for (let i = 0; i < binary.length; i++) bytes[i] = binary.charCodeAt(i);
  return bytes.buffer;
}
