import { useCallback, useEffect, useState } from "react";
import { listProjectsOn, PROJECTS_CHANGED } from "../../api/projects";
import { REMOTE_PROJECTS_CHANGED, REMOTE_STATUS, type RemoteStatus } from "../../api/remote";
import { useTauriEvent } from "../../hooks/useTauriEvent";
import { notifyError } from "../../hooks/notify";
import type { ProjectSummary } from "../../types";
import { t } from "../../i18n";

/** Keeps the project list of this machine (`server` null) or of a remote server in sync. */
export function useProjects(server: string | null = null) {
  const [projects, setProjects] = useState<ProjectSummary[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);

  const reload = useCallback(
    async function reload() {
      try {
        setProjects(await listProjectsOn(server));
        setError(null);
      } catch (err) {
        if (server) setError(err instanceof Error ? err.message : String(err));
        else notifyError(err, t("Could not load the projects"));
        setProjects([]);
      } finally {
        setLoading(false);
      }
    },
    [server],
  );

  useEffect(() => {
    setLoading(true);
    setProjects([]);
    reload();
  }, [reload]);

  useTauriEvent(PROJECTS_CHANGED, () => {
    if (!server) reload();
  });
  useTauriEvent<{ serverId: string }>(REMOTE_PROJECTS_CHANGED, (e) => {
    if (e.serverId === server) reload();
  });
  useTauriEvent<RemoteStatus>(REMOTE_STATUS, (s) => {
    if (s.serverId === server && s.state === "connected") reload();
  });

  return { projects, loading, error, reload };
}
