import { Fragment, useState, type ReactNode } from "react";
import { Button, Group, Loader, Paper, Text } from "@mantine/core";
import { IconCloudOff } from "@tabler/icons-react";
import { reconnectRemoteServer } from "../../api/remote";
import { currentServerId } from "../../api/tauri";
import { useServerStatus } from "./useRemoteStatus";
import { t } from "../../i18n";

/**
 * Wraps the app in windows that show a remote server's project: remounts everything (so every
 * screen reloads its data) when the connection comes back after missing events, and shows the
 * connection state while it is not connected.
 */
export function RemoteRoot({ children }: { children: ReactNode }) {
  const serverId = currentServerId();
  const [epoch, setEpoch] = useState(0);
  const { status, name } = useServerStatus(serverId, (s) => {
    if (s.state === "connected" && s.resync) setEpoch((n) => n + 1);
  });

  if (!serverId) return <>{children}</>;
  const down = status !== null && status.state !== "connected";
  return (
    <>
      <Fragment key={epoch}>{children}</Fragment>
      {down && (
        <Paper
          shadow="lg"
          radius="md"
          withBorder
          px="md"
          py={8}
          style={{ position: "fixed", top: 52, left: "50%", transform: "translateX(-50%)", zIndex: 400, maxWidth: 560 }}
        >
          <Group gap="sm" wrap="nowrap">
            {status.state === "connecting" ? <Loader size={16} /> : <IconCloudOff size={18} color="var(--mantine-color-red-5)" />}
            <div style={{ minWidth: 0 }}>
              <Text size="sm" fw={600}>
                {status.state === "connecting"
                  ? t("Reconnecting with {server}…", { server: name || t("the server") })
                  : t("No connection with {server}", { server: name || t("the server") })}
              </Text>
              <Text size="xs" c="dimmed">
                {status.error ?? t("The work keeps running over there; this window catches up when it reconnects.")}
              </Text>
            </div>
            {status.state === "disconnected" && (
              <Button size="xs" variant="default" onClick={() => reconnectRemoteServer(serverId)}>
                {t("Retry")}
              </Button>
            )}
          </Group>
        </Paper>
      )}
    </>
  );
}
