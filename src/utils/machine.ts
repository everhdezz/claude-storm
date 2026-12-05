import { homeDir } from "@tauri-apps/api/path";
import { listRemoteServers, remoteServerInfo } from "../api/remote";
import { currentServerId } from "../api/tauri";

/**
 * Whether this window's files live on this machine. False in remote project windows, where
 * Finder, the editor and the native file dialogs would point at paths of another Mac.
 */
export const FILES_ARE_LOCAL = currentServerId() === null;

/** Home folder of the machine that runs this window's project. */
export async function projectHomeDir(): Promise<string> {
  const server = currentServerId();
  if (!server) return homeDir();
  const info = await remoteServerInfo(server).catch(() => null);
  return info?.home || "~";
}

/** Host serving this window's services: localhost, or the remote server's address. */
export async function servicesHost(): Promise<string> {
  const server = currentServerId();
  if (!server) return "localhost";
  const found = (await listRemoteServers().catch(() => [])).find((s) => s.id === server);
  return found?.host ?? "localhost";
}
