import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";

const REMOTE_PREFIX = "remote-";

/** Where this window's project lives: `null` for this machine, else the remote server's id. */
function windowServer(): { serverId: string; projectId: string } | null {
  let label: string;
  try {
    label = getCurrentWindow().label;
  } catch {
    return null;
  }
  if (!label.startsWith(REMOTE_PREFIX)) return null;
  const rest = label.slice(REMOTE_PREFIX.length);
  const dash = rest.indexOf("-");
  if (dash <= 0) return null;
  return { serverId: rest.slice(0, dash), projectId: rest.slice(dash + 1) };
}

const WINDOW_SERVER = windowServer();

/** Remote server this window shows (null when its project is on this machine). */
export function currentServerId(): string | null {
  return WINDOW_SERVER?.serverId ?? null;
}

/** Project id of a remote project window. */
export function remoteWindowProjectId(): string | null {
  return WINDOW_SERVER?.projectId ?? null;
}

/** True in windows that show a project of a remote server. */
export function isRemoteWindow(): boolean {
  return WINDOW_SERVER !== null;
}

/** Invokes a Rust command and normalizes thrown errors into Error instances. */
export async function call<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  return callOn<T>(currentServerId(), command, args);
}

/** Runs a command on this machine (`server` null) or on a remote server. */
export async function callOn<T>(server: string | null, command: string, args?: Record<string, unknown>): Promise<T> {
  try {
    if (server) return await invoke<T>("remote_call", { serverId: server, cmd: command, args: args ?? {} });
    return await invoke<T>(command, args);
  } catch (err) {
    throw new Error(errorMessage(err));
  }
}

/** Runs a command on this machine even in a remote project's window. */
export async function callLocal<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  return callOn<T>(null, command, args);
}

/** Extracts a human readable message from anything thrown by Tauri or JS. */
export function errorMessage(err: unknown): string {
  if (err instanceof Error) return err.message;
  if (typeof err === "string") return err;
  return JSON.stringify(err);
}

function windowLabel(): string | null {
  try {
    return getCurrentWindow().label;
  } catch {
    return null;
  }
}

/**
 * Subscribes to a Tauri event for this window and returns its unsubscribe function.
 *
 * The listener is bound to this window: a plain `listen()` targets "Any" and Tauri delivers every
 * event to it, even those sent to other windows. That would let a remote server's events (its
 * settings and accounts, its projects) reach this machine's windows, and the other way around.
 */
export function subscribe<T>(event: string, handler: (payload: T) => void): Promise<UnlistenFn> {
  const label = windowLabel();
  if (!label) return listen<T>(event, (e) => handler(e.payload));
  return listen<T>(event, (e) => handler(e.payload), { target: { kind: "WebviewWindow", label } });
}
