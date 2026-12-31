import { useEffect, useState } from "react";
import {
  ActionIcon,
  Badge,
  Button,
  Code,
  Divider,
  Group,
  Menu,
  NumberInput,
  Paper,
  ScrollArea,
  Stack,
  Switch,
  Text,
  TextInput,
  Title,
  Tooltip,
} from "@mantine/core";
import { modals } from "@mantine/modals";
import { IconDotsVertical, IconPlugConnected, IconRefresh, IconServer, IconTrash } from "@tabler/icons-react";
import {
  addRemoteServer,
  DEFAULT_SERVER_PORT,
  getServerMode,
  newPairingCode,
  reconnectRemoteServer,
  removeRemoteServer,
  revokeClient,
  setLaunchAtLogin,
  setServerMode,
  updateRemoteServer,
  type RemoteServer,
  type ServerMode,
} from "../../api/remote";
import { notifyError, notifySuccess } from "../../hooks/notify";
import { relativeTime } from "../../utils/time";
import { ControlMcpSection } from "./ControlMcpSection";
import { useRemoteServers } from "./useRemoteStatus";
import classes from "../welcome/welcome.module.css";
import { t } from "../../i18n";

/** Color and text of a server's connection state. */
export function statusBadge(server: RemoteServer): { color: string; label: string } {
  switch (server.status?.state) {
    case "connected":
      return { color: "teal", label: t("Connected") };
    case "disconnected":
      return { color: "red", label: t("Disconnected") };
    default:
      return { color: "yellow", label: t("Connecting…") };
  }
}

/** Welcome pane: servers this app shows projects from, and this machine's own server mode. */
export function ServersPane() {
  return (
    <ScrollArea className={classes.list} type="auto">
      <Stack gap="lg" p="lg">
        <RemoteServersSection />
        <Divider />
        <ServerModeSection />
        <Divider />
        <ControlMcpSection />
      </Stack>
    </ScrollArea>
  );
}

function RemoteServersSection() {
  const { servers, setServers } = useRemoteServers();
  const [host, setHost] = useState("");
  const [port, setPort] = useState<number>(DEFAULT_SERVER_PORT);
  const [code, setCode] = useState("");
  const [busy, setBusy] = useState(false);

  async function add() {
    setBusy(true);
    try {
      setServers(await addRemoteServer(host, port, code));
      setHost("");
      setCode("");
      notifySuccess(t("Server added. Its projects now appear in Projects."));
    } catch (err) {
      notifyError(err, t("Could not pair with the server"));
    } finally {
      setBusy(false);
    }
  }

  function edit(server: RemoteServer) {
    let nextHost = server.host;
    let nextPort = server.port;
    modals.openConfirmModal({
      title: t("Server address"),
      centered: true,
      children: (
        <Stack gap="xs">
          <TextInput label={t("Address")} defaultValue={server.host} onChange={(e) => (nextHost = e.currentTarget.value)} />
          <NumberInput label={t("Port")} defaultValue={server.port} min={1024} max={65535} onChange={(v) => (nextPort = Number(v) || server.port)} />
        </Stack>
      ),
      labels: { confirm: t("Save"), cancel: t("Cancel") },
      onConfirm: () => updateRemoteServer(server.id, nextHost, nextPort).then(setServers).catch((e) => notifyError(e)),
    });
  }

  function remove(server: RemoteServer) {
    modals.openConfirmModal({
      title: t("Remove “{server}”", { server: server.name }),
      centered: true,
      children: <Text size="sm">{t("Its windows close here. Nothing changes on the server: its projects and sessions keep running.")}</Text>,
      labels: { confirm: t("Remove"), cancel: t("Cancel") },
      confirmProps: { color: "red" },
      onConfirm: () => removeRemoteServer(server.id).then(setServers).catch((e) => notifyError(e)),
    });
  }

  return (
    <Stack gap="sm">
      <div>
        <Title order={5}>{t("Remote servers")}</Title>
        <Text size="sm" c="dimmed">
          {t("Other Macs in server mode (over Tailscale). Their projects run over there; this app only shows them.")}
        </Text>
      </div>
      {servers.map((server) => {
        const badge = statusBadge(server);
        return (
          <Paper key={server.id} withBorder radius="md" p="sm">
            <Group wrap="nowrap" gap="sm">
              <IconServer size={20} stroke={1.6} />
              <div style={{ flex: 1, minWidth: 0 }}>
                <Group gap={8} wrap="nowrap">
                  <Text fw={500} truncate>
                    {server.name}
                  </Text>
                  <Badge size="xs" variant="light" color={badge.color}>
                    {badge.label}
                  </Badge>
                </Group>
                <Text size="xs" c="dimmed" truncate>
                  {server.host}:{server.port}
                  {server.status?.state === "disconnected" && server.status.error ? ` · ${server.status.error}` : ""}
                </Text>
              </div>
              <Tooltip label={t("Reconnect")}>
                <ActionIcon variant="subtle" color="gray" onClick={() => reconnectRemoteServer(server.id)} aria-label={t("Reconnect")}>
                  <IconRefresh size={16} />
                </ActionIcon>
              </Tooltip>
              <Menu position="bottom-end" withinPortal>
                <Menu.Target>
                  <ActionIcon variant="subtle" color="gray" aria-label={t("Actions")}>
                    <IconDotsVertical size={16} />
                  </ActionIcon>
                </Menu.Target>
                <Menu.Dropdown>
                  <Menu.Item onClick={() => edit(server)}>{t("Change address…")}</Menu.Item>
                  <Menu.Item color="red" leftSection={<IconTrash size={14} />} onClick={() => remove(server)}>
                    {t("Remove")}
                  </Menu.Item>
                </Menu.Dropdown>
              </Menu>
            </Group>
          </Paper>
        );
      })}
      <Paper withBorder radius="md" p="sm">
        <Text size="sm" fw={500} mb={6}>
          {t("Add a server")}
        </Text>
        <Text size="xs" c="dimmed" mb="xs">
          {t("On the other Mac turn on server mode (below, in its own ClaudeStorm) and press “Pairing code”.")}
        </Text>
        <Group align="flex-end" gap="xs" wrap="nowrap">
          <TextInput
            style={{ flex: 1 }}
            label={t("Address")}
            placeholder="mac-mini.tail1234.ts.net · 100.x.y.z"
            value={host}
            onChange={(e) => setHost(e.currentTarget.value)}
          />
          <NumberInput w={100} label={t("Port")} value={port} min={1024} max={65535} onChange={(v) => setPort(Number(v) || DEFAULT_SERVER_PORT)} />
          <TextInput w={110} label={t("Code")} placeholder="123456" value={code} onChange={(e) => setCode(e.currentTarget.value)} />
          <Button leftSection={<IconPlugConnected size={16} />} loading={busy} disabled={!host.trim() || code.trim().length < 6} onClick={add}>
            {t("Pair")}
          </Button>
        </Group>
      </Paper>
    </Stack>
  );
}

function ServerModeSection() {
  const [mode, setMode] = useState<ServerMode | null>(null);
  const [port, setPort] = useState<number>(DEFAULT_SERVER_PORT);
  const [name, setName] = useState("");
  const [code, setCode] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  function show(next: ServerMode) {
    setMode(next);
    setPort(next.port);
    setName(next.name);
  }

  useEffect(() => {
    getServerMode().then(show).catch((e) => notifyError(e));
    const timer = window.setInterval(() => getServerMode().then(setMode).catch(() => undefined), 5000);
    return () => window.clearInterval(timer);
  }, []);

  async function save(enabled: boolean) {
    setBusy(true);
    try {
      show(await setServerMode(enabled, port, name));
    } catch (err) {
      notifyError(err);
    } finally {
      setBusy(false);
    }
  }

  if (!mode) return null;
  const dirty = port !== mode.port || name !== mode.name;
  return (
    <Stack gap="sm">
      <Group justify="space-between" align="flex-start" wrap="nowrap">
        <div>
          <Title order={5}>{t("Server mode (this Mac)")}</Title>
          <Text size="sm" c="dimmed">
            {t("Lets other ClaudeStorm apps connect to this Mac and work on its projects. Closing windows no longer stops the work, and the app keeps running without windows.")}
          </Text>
        </div>
        <Switch checked={mode.enabled} disabled={busy} onChange={(e) => save(e.currentTarget.checked)} size="md" />
      </Group>

      <Group gap="xs" align="flex-end" wrap="nowrap">
        <TextInput style={{ flex: 1 }} label={t("Name clients see")} placeholder={mode.defaultName} value={name} onChange={(e) => setName(e.currentTarget.value)} />
        <NumberInput w={110} label={t("Port")} value={port} min={1024} max={65535} onChange={(v) => setPort(Number(v) || DEFAULT_SERVER_PORT)} />
        <Button variant="default" disabled={!dirty} loading={busy} onClick={() => save(mode.enabled)}>
          {t("Save")}
        </Button>
      </Group>

      {mode.enabled && (
        <Paper withBorder radius="md" p="sm">
          <Stack gap={6}>
            {mode.status.error ? (
              <Text size="sm" c="red">
                {t("Cannot listen on port {port}: {error}", { port: mode.port, error: mode.status.error })}
              </Text>
            ) : (
              <Text size="sm">
                {t("Listening on port {port}.", { port: mode.port })}{" "}
                {mode.addresses.length > 0 ? (
                  <>
                    {t("Tailscale address:")} {mode.addresses.map((a) => <Code key={a}>{a}</Code>)}
                  </>
                ) : (
                  <Text span c="yellow" size="sm">
                    {t("No Tailscale address found: is Tailscale on?")}
                  </Text>
                )}
              </Text>
            )}
            <Group gap="xs">
              <Button
                size="xs"
                variant="light"
                onClick={() => newPairingCode().then(setCode).catch((e) => notifyError(e))}
              >
                {t("Pairing code")}
              </Button>
              {code && (
                <Text size="sm">
                  <Code fz="lg" fw={700}>
                    {code}
                  </Code>{" "}
                  <Text span size="xs" c="dimmed">
                    {t("valid for 5 minutes, once")}
                  </Text>
                </Text>
              )}
            </Group>
            <Switch
              mt={4}
              label={t("Start at login, without a window")}
              description={t("Installs a LaunchAgent so this Mac serves even after a restart.")}
              checked={mode.launchAtLogin}
              onChange={(e) => setLaunchAtLogin(e.currentTarget.checked).then(show).catch((err) => notifyError(err))}
            />
          </Stack>
        </Paper>
      )}

      {mode.clients.length > 0 && (
        <Stack gap={6}>
          <Text size="sm" fw={500}>
            {t("Paired devices")}
          </Text>
          {mode.clients.map((client) => {
            const online = mode.status.connected.includes(client.id);
            return (
              <Group key={client.id} gap="sm" wrap="nowrap">
                <Badge size="xs" variant="dot" color={online ? "teal" : "gray"}>
                  {online ? t("online") : t("offline")}
                </Badge>
                <Text size="sm" style={{ flex: 1 }} truncate>
                  {client.name}
                </Text>
                <Text size="xs" c="dimmed">
                  {client.lastSeen ? t("seen {when}", { when: relativeTime(client.lastSeen) }) : t("never connected")}
                </Text>
                <Tooltip label={t("Revoke access")}>
                  <ActionIcon
                    variant="subtle"
                    color="red"
                    aria-label={t("Revoke access")}
                    onClick={() =>
                      revokeClient(client.id)
                        .then(() => getServerMode().then(setMode))
                        .catch((e) => notifyError(e))
                    }
                  >
                    <IconTrash size={14} />
                  </ActionIcon>
                </Tooltip>
              </Group>
            );
          })}
        </Stack>
      )}
    </Stack>
  );
}
