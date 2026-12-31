import { useCallback, useEffect, useState } from "react";
import { listProjectsOn, PROJECTS_CHANGED } from "../../api/projects";
import { REMOTE_PROJECTS_CHANGED, REMOTE_STATUS, type RemoteServer, type RemoteStatus } from "../../api/remote";
import { errorMessage } from "../../api/tauri";
import { useTauriEvent } from "../../hooks/useTauriEvent";
import type { ProjectSummary } from "../../types";
import { useRemoteServers } from "../remote/useRemoteStatus";
import { t } from "../../i18n";

interface Listing {
  projects: ProjectSummary[];
  loading: boolean;
  error: string | null;
}

/** The projects of one machine: this one (`server` null) or a remote server. */
export interface ProjectGroup extends Listing {
  key: string;
  server: RemoteServer | null;
  name: string;
}

/** A project plus the machine it lives on. */
export interface LocatedProject {
  serverId: string | null;
  project: ProjectSummary;
}

const LOCAL = "local";
const PENDING: Listing = { projects: [], loading: true, error: null };

/**
 * Projects of this machine and of every remote server, one group each. Machines load on their own,
 * so an unreachable server never holds back the others. Nothing loads while `enabled` is false.
 */
export function useAllProjects(enabled = true): ProjectGroup[] {
  const { servers } = useRemoteServers();
  const [listings, setListings] = useState<Record<string, Listing>>({});
  const serverIds = servers.map((s) => s.id).join(",");

  const load = useCallback(async (serverId: string | null) => {
    const key = serverId ?? LOCAL;
    try {
      const projects = await listProjectsOn(serverId);
      setListings((prev) => ({ ...prev, [key]: { projects, loading: false, error: null } }));
    } catch (err) {
      // Keeps what was already listed: the server may only be away for a moment.
      setListings((prev) => ({ ...prev, [key]: { projects: prev[key]?.projects ?? [], loading: false, error: errorMessage(err) } }));
    }
  }, []);

  useEffect(() => {
    if (enabled) void load(null);
  }, [enabled, load]);

  useEffect(() => {
    if (enabled && serverIds) for (const id of serverIds.split(",")) void load(id);
  }, [enabled, serverIds, load]);

  useTauriEvent(PROJECTS_CHANGED, () => {
    if (enabled) void load(null);
  });
  useTauriEvent<{ serverId: string }>(REMOTE_PROJECTS_CHANGED, (e) => {
    if (enabled) void load(e.serverId);
  });
  useTauriEvent<RemoteStatus>(REMOTE_STATUS, (s) => {
    if (enabled && s.state === "connected") void load(s.serverId);
  });

  return [
    { key: LOCAL, server: null, name: t("This Mac"), ...(listings[LOCAL] ?? PENDING) },
    ...servers.map((server) => ({ key: server.id, server, name: server.name, ...(listings[server.id] ?? PENDING) })),
  ];
}

/** Groups with only the projects whose name or folder contains `query`. */
export function filterGroups(groups: ProjectGroup[], query: string): ProjectGroup[] {
  const needle = query.trim().toLowerCase();
  if (!needle) return groups;
  return groups.map((g) => ({
    ...g,
    projects: g.projects.filter((p) => p.name.toLowerCase().includes(needle) || (p.rootHint ?? "").toLowerCase().includes(needle)),
  }));
}

/** Every project of the groups, in the order they are shown. */
export function flattenGroups(groups: ProjectGroup[]): LocatedProject[] {
  return groups.flatMap((g) => g.projects.map((project) => ({ serverId: g.server?.id ?? null, project })));
}
