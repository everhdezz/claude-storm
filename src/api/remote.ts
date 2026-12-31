import { call, callLocal, currentServerId } from "./tauri";

/** Sent by the backend whenever a remote server connects, disconnects or must be reloaded. */
export const REMOTE_STATUS = "remote-status";
/** A remote server's project list changed. */
export const REMOTE_PROJECTS_CHANGED = "remote-projects-changed";

export interface ServerInfo {
  name: string;
  version: string;
  home: string;
}

export interface RemoteStatus {
  serverId: string;
  state: "connecting" | "connected" | "disconnected";
  error: string | null;
  /** The window missed events that are gone: it must reload its data. */
  resync: boolean;
  info: ServerInfo | null;
}

export interface RemoteServer {
  id: string;
  name: string;
  host: string;
  port: number;
  status: RemoteStatus | null;
}

export interface PairedClient {
  id: string;
  name: string;
  createdAt: string;
  lastSeen: string | null;
}

export interface ServerMode {
  enabled: boolean;
  port: number;
  name: string;
  defaultName: string;
  clients: PairedClient[];
  status: { listening: boolean; port: number; error: string | null; connected: string[] };
  addresses: string[];
  launchAtLogin: boolean;
}

export const DEFAULT_SERVER_PORT = 47823;

// ---- Client side (always this machine) ----

export function listRemoteServers(): Promise<RemoteServer[]> {
  return callLocal("remote_servers");
}

/** Pairs with a server using the 6-digit code it shows, then connects. */
export function addRemoteServer(host: string, port: number, code: string): Promise<RemoteServer[]> {
  return callLocal("remote_server_add", { host, port, code });
}

export function updateRemoteServer(id: string, host: string, port: number): Promise<RemoteServer[]> {
  return callLocal("remote_server_update", { id, host, port });
}

export function removeRemoteServer(id: string): Promise<RemoteServer[]> {
  return callLocal("remote_server_remove", { id });
}

export function reconnectRemoteServer(id: string): Promise<void> {
  return callLocal("remote_reconnect", { id });
}

export function remoteServerInfo(serverId: string): Promise<ServerInfo | null> {
  return callLocal("remote_server_info", { serverId });
}

/** Copies files of this machine to the window's server; returns their paths over there. */
export function uploadToServer(paths: string[]): Promise<string[]> {
  const serverId = currentServerId();
  if (!serverId || paths.length === 0) return Promise.resolve(paths);
  return callLocal("remote_upload", { serverId, paths });
}

/** Copies an API-key account of this machine to a server (the key never reaches the UI); returns its alias. */
export function copyAccountToServer(serverId: string, accountId: string): Promise<string> {
  return callLocal("remote_copy_account", { serverId, accountId });
}

export function openRemoteProjectWindow(serverId: string, projectId: string, title?: string): Promise<void> {
  return callLocal("open_remote_project_window", { serverId, projectId, title: title ?? null });
}

// ---- Server mode (this machine serves others) ----

export function getServerMode(): Promise<ServerMode> {
  return callLocal("server_mode_get");
}

export function setServerMode(enabled: boolean, port: number, name: string): Promise<ServerMode> {
  return callLocal("server_mode_set", { enabled, port, name });
}

export function newPairingCode(): Promise<string> {
  return callLocal("server_pairing_code");
}

export function revokeClient(clientId: string): Promise<void> {
  return callLocal("server_revoke_client", { clientId });
}

export function setLaunchAtLogin(on: boolean): Promise<ServerMode> {
  return callLocal("server_launch_at_login", { on });
}

// ---- Control MCP (assistants outside the app) ----

export interface ControlMcp {
  enabled: boolean;
  port: number;
  token: string | null;
  listening: boolean;
  error: string | null;
  /** Tailscale addresses of this machine. */
  addresses: string[];
}

export const DEFAULT_CONTROL_PORT = 47824;

export function getControlMcp(): Promise<ControlMcp> {
  return callLocal("control_mcp_get");
}

export function setControlMcp(enabled: boolean, port: number): Promise<ControlMcp> {
  return callLocal("control_mcp_set", { enabled, port });
}

/** Replaces the token; assistants using the old one lose access. */
export function newControlToken(): Promise<ControlMcp> {
  return callLocal("control_mcp_new_token");
}

// ---- Folders of the server (remote folder picker) ----

export interface DirListing {
  path: string;
  parent: string | null;
  dirs: { name: string; path: string; isRepo: boolean }[];
}

/** Sub-folders of a folder of the window's server (its home folder when `path` is null). */
export function listServerDirs(path: string | null): Promise<DirListing> {
  return call("fs_list_dirs", { path });
}
