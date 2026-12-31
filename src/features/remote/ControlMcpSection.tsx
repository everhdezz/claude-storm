import { useEffect, useState } from "react";
import { Button, Group, NumberInput, Paper, Stack, Switch, Text, Title } from "@mantine/core";
import { modals } from "@mantine/modals";
import { DEFAULT_CONTROL_PORT, getControlMcp, newControlToken, setControlMcp, type ControlMcp } from "../../api/remote";
import { notifyError } from "../../hooks/notify";
import { CopyablePre } from "../sessions/CopyablePre";
import sessionClasses from "../sessions/sessions.module.css";
import { t } from "../../i18n";

/** Command that registers this machine's control MCP in a Claude Code. Its chats block that name. */
function addCommand(host: string, control: ControlMcp): string {
  return `claude mcp add --transport http --scope user claudestorm-control http://${host}:${control.port}/mcp --header "Authorization: Bearer ${control.token}"`;
}

/** Settings of the MCP server that lets an assistant outside the app control ClaudeStorm. */
export function ControlMcpSection() {
  const [control, setControl] = useState<ControlMcp | null>(null);
  const [port, setPort] = useState<number>(DEFAULT_CONTROL_PORT);
  const [busy, setBusy] = useState(false);

  function show(next: ControlMcp) {
    setControl(next);
    setPort(next.port);
  }

  useEffect(() => {
    getControlMcp().then(show).catch((e) => notifyError(e));
  }, []);

  async function run(change: Promise<ControlMcp>) {
    setBusy(true);
    try {
      show(await change);
    } catch (err) {
      notifyError(err);
    } finally {
      setBusy(false);
    }
  }

  function renewToken() {
    modals.openConfirmModal({
      title: t("New token"),
      centered: true,
      children: <Text size="sm">{t("Assistants using the current token lose access until you register them again.")}</Text>,
      labels: { confirm: t("New token"), cancel: t("Cancel") },
      onConfirm: () => void run(newControlToken()),
    });
  }

  if (!control) return null;
  return (
    <Stack gap="sm">
      <Group justify="space-between" align="flex-start" wrap="nowrap">
        <div>
          <Title order={5}>{t("MCP for assistants")}</Title>
          <Text size="sm" c="dimmed">
            {t("Lets a Claude Code outside this app, on this machine or in your tailnet, control ClaudeStorm: create chats, write to them and answer their permissions and questions. While it is on, closing windows does not stop the work.")}
          </Text>
        </div>
        <Switch
          aria-label={t("MCP for assistants")}
          checked={control.enabled}
          disabled={busy}
          onChange={(e) => void run(setControlMcp(e.currentTarget.checked, port))}
          size="md"
        />
      </Group>
      <Group gap="xs" align="flex-end">
        <NumberInput w={110} label={t("Port")} value={port} min={1024} max={65535} onChange={(v) => setPort(Number(v) || DEFAULT_CONTROL_PORT)} />
        <Button variant="default" disabled={port === control.port} loading={busy} onClick={() => void run(setControlMcp(control.enabled, port))}>
          {t("Save")}
        </Button>
      </Group>
      {control.enabled && (
        <Paper withBorder radius="md" p="sm">
          <Stack gap="xs">
            {control.error && (
              <Text size="sm" c="red">
                {t("Cannot listen on port {port}: {error}", { port: control.port, error: control.error })}
              </Text>
            )}
            <Text size="sm">{t("Run this where the assistant is. The token gives full control of ClaudeStorm: do not share it.")}</Text>
            <Text size="xs" c="dimmed">
              {t("On this machine")}
            </Text>
            <CopyablePre className={`${sessionClasses.code} selectable`}>{addCommand("127.0.0.1", control)}</CopyablePre>
            {control.addresses.map((address) => (
              <div key={address}>
                <Text size="xs" c="dimmed" mb={4}>
                  {t("On another machine, over Tailscale ({address})", { address })}
                </Text>
                <CopyablePre className={`${sessionClasses.code} selectable`}>{addCommand(address, control)}</CopyablePre>
              </div>
            ))}
            <Group>
              <Button size="xs" variant="light" color="red" disabled={busy} onClick={renewToken}>
                {t("New token")}
              </Button>
            </Group>
          </Stack>
        </Paper>
      )}
    </Stack>
  );
}
