import { useEffect, useState } from "react";
import { ActionIcon, Badge, Group, Menu, ScrollArea, Text, TextInput, Tooltip, UnstyledButton } from "@mantine/core";
import { IconChevronDown, IconFolders, IconSearch, IconServer, IconSettings } from "@tabler/icons-react";
import { currentServerId } from "../../api/tauri";
import { useServerStatus } from "../remote/useRemoteStatus";
import { focusWelcomeWindow, openProjectWindowOn } from "../../api/projects";
import { notifyError } from "../../hooks/notify";
import { ProjectAvatar } from "../welcome/ProjectAvatar";
import { ProjectGroupHeader } from "../welcome/ProjectGroupHeader";
import { filterGroups, flattenGroups, useAllProjects, type LocatedProject } from "../welcome/useProjects";
import { KeepAwakeButton } from "./KeepAwakeButton";
import classes from "./titlebar.module.css";
import { t } from "../../i18n";

const IS_MAC = navigator.userAgent.includes("Mac");

/** WebStorm-like window header: project switcher on the left, draggable empty space. */
interface ProjectTitleBarProps {
  projectId: string;
  projectName: string;
  color: string | null;
  onSettings: () => void;
  onSearch: () => void;
}

export function ProjectTitleBar({ projectId, projectName, color, onSettings, onSearch }: ProjectTitleBarProps) {
  const [menuOpen, setMenuOpen] = useState(false);
  const [query, setQuery] = useState("");

  useEffect(() => {
    if (!menuOpen) setQuery("");
  }, [menuOpen]);

  const all = useAllProjects(menuOpen);
  const hasServers = all.length > 1;
  const groups = filterGroups(all, query);
  const visible = flattenGroups(groups);
  const isCurrent = (v: LocatedProject) => v.serverId === currentServerId() && v.project.id === projectId;

  async function open({ serverId, project }: LocatedProject) {
    try {
      await openProjectWindowOn(serverId, project.id, project.name);
    } catch (err) {
      notifyError(err, t("Could not open the project"));
    }
  }

  return (
    <header
      className={classes.bar}
      style={{
        paddingLeft: IS_MAC ? 80 : 10,
        background: color ? `linear-gradient(90deg, ${color}66 0%, ${color}26 38%, transparent 70%)` : undefined,
      }}
      data-tauri-drag-region
    >
      <Menu
        opened={menuOpen}
        onChange={setMenuOpen}
        position="bottom-start"
        width={300}
        withinPortal
        classNames={{ itemLabel: classes.menuItemLabel }}
      >
        <Menu.Target>
          <UnstyledButton className={classes.switcher}>
            <Group gap={8} wrap="nowrap">
              <ProjectAvatar name={projectName} size={20} />
              <Text size="sm" fw={600}>
                {projectName}
              </Text>
              <IconChevronDown size={14} stroke={1.8} />
            </Group>
          </UnstyledButton>
        </Menu.Target>
        <Menu.Dropdown>
          <TextInput
            data-autofocus
            size="xs"
            m={4}
            mb={6}
            placeholder={t("Search projects")}
            leftSection={<IconSearch size={14} />}
            value={query}
            onChange={(e) => setQuery(e.currentTarget.value)}
            onKeyDown={(e) => {
              // Arrow keys fall through to the menu, which moves focus to the first item.
              if (e.key !== "Enter") return;
              const first = visible.find((v) => !isCurrent(v));
              if (first) {
                setMenuOpen(false);
                void open(first);
              }
            }}
          />
          {!hasServers && <Menu.Label>{t("Recent projects")}</Menu.Label>}
          <ScrollArea.Autosize mah={380} type="auto">
            {visible.length === 0 && query.trim() && (
              <Text size="xs" c="dimmed" px="sm" py={6}>
                {t("No projects match “{query}”.", { query: query.trim() })}
              </Text>
            )}
            {groups.map((group) => (
              <div key={group.key}>
                {hasServers && (group.projects.length > 0 || !query.trim()) && <ProjectGroupHeader group={group} />}
                {hasServers && group.projects.length === 0 && !query.trim() && (
                  <Text size="xs" c="dimmed" px="sm" py={6}>
                    {group.loading ? t("Loading…") : (group.error ?? t("No projects here yet"))}
                  </Text>
                )}
                {group.projects.map((p) => {
                  const item = { serverId: group.server?.id ?? null, project: p };
                  const current = isCurrent(item);
                  return (
                    <Menu.Item
                      key={p.id}
                      disabled={current}
                      leftSection={<ProjectAvatar name={p.name} size={18} />}
                      rightSection={p.isOpen && !current ? <Text size="xs" c="dimmed">{t("open")}</Text> : undefined}
                      onClick={() => open(item)}
                    >
                      <Text size="sm" truncate>
                        {p.name}
                      </Text>
                      {p.rootHint && (
                        <Text size="xs" c="dimmed" truncate title={p.rootHint}>
                          {p.rootHint}
                        </Text>
                      )}
                    </Menu.Item>
                  );
                })}
              </div>
            ))}
          </ScrollArea.Autosize>
          <Menu.Divider />
          <Menu.Item leftSection={<IconFolders size={14} />} onClick={() => focusWelcomeWindow()}>
            {t("All projects…")}
          </Menu.Item>
        </Menu.Dropdown>
      </Menu>
      <ServerBadge />
      <div style={{ flex: 1 }} data-tauri-drag-region />
      <Tooltip label={t("Search everywhere (double ⇧ · ⌘⇧F for text)")}>
        <ActionIcon variant="subtle" color="gray" onClick={onSearch} aria-label={t("Search everywhere")}>
          <IconSearch size={18} stroke={1.6} />
        </ActionIcon>
      </Tooltip>
      <KeepAwakeButton />
      <Tooltip label={t("Settings")}>
        <ActionIcon variant="subtle" color="gray" onClick={onSettings} aria-label={t("Settings")}>
          <IconSettings size={18} stroke={1.6} />
        </ActionIcon>
      </Tooltip>
    </header>
  );
}

/** In a remote project's window: which server it runs on and whether it is connected. */
function ServerBadge() {
  const serverId = currentServerId();
  const { status, name } = useServerStatus(serverId);
  if (!serverId) return null;
  const color = status?.state === "connected" ? "teal" : status?.state === "disconnected" ? "red" : "yellow";
  const label =
    status?.state === "connected" ? t("Running on {server}", { server: name }) : status?.state === "disconnected" ? t("Disconnected") : t("Connecting…");
  return (
    <Tooltip label={label}>
      <Badge ml={8} variant="light" color={color} leftSection={<IconServer size={12} />} style={{ textTransform: "none" }}>
        {name || "…"}
      </Badge>
    </Tooltip>
  );
}
