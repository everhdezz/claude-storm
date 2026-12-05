import { useEffect, useState } from "react";
import { listRemoteServers, REMOTE_STATUS, type RemoteServer, type RemoteStatus } from "../../api/remote";
import { useTauriEvent } from "../../hooks/useTauriEvent";

/** Saved remote servers with their live connection state. */
export function useRemoteServers() {
  const [servers, setServers] = useState<RemoteServer[]>([]);
  const [loaded, setLoaded] = useState(false);

  useEffect(() => {
    listRemoteServers()
      .then(setServers)
      .catch(() => setServers([]))
      .finally(() => setLoaded(true));
  }, []);

  useTauriEvent<RemoteStatus>(REMOTE_STATUS, (status) =>
    setServers((prev) => prev.map((s) => (s.id === status.serverId ? { ...s, status, name: status.info?.name ?? s.name } : s))),
  );

  return { servers, setServers, loaded };
}

/** Live connection state of one server (null until known). */
export function useServerStatus(serverId: string | null, onStatus?: (status: RemoteStatus) => void) {
  const [status, setStatus] = useState<RemoteStatus | null>(null);
  const [name, setName] = useState("");

  useEffect(() => {
    if (!serverId) return;
    listRemoteServers()
      .then((list) => {
        const server = list.find((s) => s.id === serverId);
        if (!server) return;
        setName(server.name);
        if (server.status) setStatus(server.status);
      })
      .catch(() => undefined);
  }, [serverId]);

  useTauriEvent<RemoteStatus>(REMOTE_STATUS, (s) => {
    if (s.serverId !== serverId) return;
    setStatus(s);
    if (s.info?.name) setName(s.info.name);
    onStatus?.(s);
  });

  return { status, name };
}
