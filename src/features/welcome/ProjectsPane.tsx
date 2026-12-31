import { useState } from "react";
import { Button, Center, Loader, Menu, ScrollArea, Stack, Text, TextInput } from "@mantine/core";
import { modals } from "@mantine/modals";
import { IconChevronDown, IconDeviceLaptop, IconSearch, IconServer } from "@tabler/icons-react";
import { createProjectOn, deleteProjectOn, openProjectWindowOn, renameProjectOn } from "../../api/projects";
import { notifyError } from "../../hooks/notify";
import { ProjectNameModal } from "./ProjectNameModal";
import { ProjectGroupHeader } from "./ProjectGroupHeader";
import { ProjectRow } from "./ProjectRow";
import { useListKeyboard } from "./useListKeyboard";
import { filterGroups, flattenGroups, useAllProjects, type LocatedProject } from "./useProjects";
import classes from "./welcome.module.css";
import { t } from "../../i18n";

type Dialog = { kind: "create"; serverId: string | null } | { kind: "rename"; target: LocatedProject } | null;

/** Searchable list of the projects of this Mac and of every remote server, one category per machine. */
export function ProjectsPane() {
  const all = useAllProjects();
  const [dialog, setDialog] = useState<Dialog>(null);
  const [query, setQuery] = useState("");
  const [selectedIndex, setSelectedIndex] = useState(0);

  const hasServers = all.length > 1;
  const groups = filterGroups(all, query);
  const visible = flattenGroups(groups);
  const isEmpty = all.every((g) => g.projects.length === 0);
  const loading = all.every((g) => g.loading);
  // While searching, categories without matches are left out.
  const shown = groups.filter((g) => g.projects.length > 0 || (!query.trim() && hasServers));

  async function open({ serverId, project }: LocatedProject) {
    try {
      await openProjectWindowOn(serverId, project.id, project.name);
    } catch (err) {
      notifyError(err, t("Could not open the project"));
    }
  }

  useListKeyboard({ items: visible, selectedIndex, onSelectIndex: setSelectedIndex, onActivate: open });

  async function handleCreate(name: string) {
    if (dialog?.kind !== "create") return;
    const { serverId } = dialog;
    try {
      const created = await createProjectOn(serverId, name);
      await openProjectWindowOn(serverId, created.id, created.name);
    } catch (err) {
      notifyError(err);
    }
  }

  async function handleRename(name: string) {
    if (dialog?.kind !== "rename") return;
    try {
      await renameProjectOn(dialog.target.serverId, dialog.target.project.id, name);
    } catch (err) {
      notifyError(err);
    }
  }

  function confirmDelete({ serverId, project }: LocatedProject) {
    modals.openConfirmModal({
      title: t("Remove “{project}”", { project: project.name }),
      centered: true,
      children: (
        <Text size="sm">
          {t("Only the project entry in ClaudeStorm is removed. Repos and files on disk are not touched.")}
        </Text>
      ),
      labels: { confirm: t("Remove"), cancel: t("Cancel") },
      confirmProps: { color: "red" },
      onConfirm: () => deleteProjectOn(serverId, project.id).catch((err) => notifyError(err)),
    });
  }

  return (
    <>
      <div className={classes.toolbar}>
        <TextInput
          className={classes.search}
          placeholder={t("Search projects")}
          leftSection={<IconSearch size={18} />}
          value={query}
          autoFocus
          onChange={(e) => {
            setQuery(e.currentTarget.value);
            setSelectedIndex(0);
          }}
        />
        {hasServers ? (
          <Menu position="bottom-end" withinPortal>
            <Menu.Target>
              <Button variant="default" rightSection={<IconChevronDown size={14} />}>
                {t("New project")}
              </Button>
            </Menu.Target>
            <Menu.Dropdown>
              <Menu.Label>{t("Create it on")}</Menu.Label>
              {all.map((g) => (
                <Menu.Item
                  key={g.key}
                  leftSection={g.server ? <IconServer size={14} /> : <IconDeviceLaptop size={14} />}
                  disabled={g.server !== null && g.server.status?.state !== "connected"}
                  onClick={() => setDialog({ kind: "create", serverId: g.server?.id ?? null })}
                >
                  {g.name}
                </Menu.Item>
              ))}
            </Menu.Dropdown>
          </Menu>
        ) : (
          <Button variant="default" onClick={() => setDialog({ kind: "create", serverId: null })}>
            {t("New project")}
          </Button>
        )}
      </div>

      <ScrollArea className={classes.list} type="auto">
        {loading ? (
          <Center py="xl">
            <Loader size="sm" />
          </Center>
        ) : shown.length === 0 ? (
          <Center py={80}>
            <Stack align="center" gap={4}>
              <Text fw={600}>{isEmpty ? t("You have no projects yet") : t("No results")}</Text>
              <Text size="sm" c="dimmed">
                {isEmpty ? t("Create one and add the repos you work with.") : t("Try another name.")}
              </Text>
            </Stack>
          </Center>
        ) : (
          <div role="listbox">
            {shown.map((group) => (
              <div key={group.key} role="group" aria-label={group.name}>
                {hasServers && <ProjectGroupHeader group={group} />}
                {group.projects.length === 0 && (
                  <Text size="sm" c="dimmed" px={12} py={6}>
                    {group.loading ? t("Loading…") : (group.error ?? t("No projects here yet"))}
                  </Text>
                )}
                {group.projects.map((p) => {
                  const index = visible.findIndex((v) => v.project === p);
                  const item = visible[index]!;
                  return (
                    <ProjectRow
                      key={p.id}
                      project={p}
                      selected={index === selectedIndex}
                      onSelect={() => setSelectedIndex(index)}
                      onOpen={() => open(item)}
                      onRename={() => setDialog({ kind: "rename", target: item })}
                      onDelete={() => confirmDelete(item)}
                    />
                  );
                })}
              </div>
            ))}
          </div>
        )}
      </ScrollArea>

      <ProjectNameModal
        opened={dialog !== null}
        title={dialog?.kind === "rename" ? t("Rename project") : t("New project")}
        submitLabel={dialog?.kind === "rename" ? t("Save") : t("Create and open")}
        initialName={dialog?.kind === "rename" ? dialog.target.project.name : ""}
        onClose={() => setDialog(null)}
        onSubmit={dialog?.kind === "rename" ? handleRename : handleCreate}
      />
    </>
  );
}
