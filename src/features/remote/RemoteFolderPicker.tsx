import { useEffect, useState } from "react";
import { ActionIcon, Badge, Button, Checkbox, Group, Loader, ScrollArea, Stack, Text, TextInput } from "@mantine/core";
import { modals } from "@mantine/modals";
import { IconArrowUp, IconFolder, IconHome } from "@tabler/icons-react";
import { listServerDirs, type DirListing } from "../../api/remote";
import { errorMessage } from "../../api/tauri";
import { t } from "../../i18n";

/** Lets the user pick folders of the remote server (the native dialog only sees this machine). */
export function pickServerFolders(title: string): Promise<string[]> {
  return new Promise((resolve) => {
    let done = false;
    const finish = (paths: string[]) => {
      if (done) return;
      done = true;
      resolve(paths);
      modals.close(id);
    };
    const id = modals.open({
      title,
      size: 620,
      centered: true,
      onClose: () => finish([]),
      children: <FolderBrowser onDone={finish} />,
    });
  });
}

function FolderBrowser({ onDone }: { onDone: (paths: string[]) => void }) {
  const [listing, setListing] = useState<DirListing | null>(null);
  const [path, setPath] = useState<string | null>(null);
  const [typed, setTyped] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [picked, setPicked] = useState<string[]>([]);

  useEffect(() => {
    setError(null);
    listServerDirs(path)
      .then((l) => {
        setListing(l);
        setTyped(l.path);
      })
      .catch((err) => setError(errorMessage(err)));
  }, [path]);

  const toggle = (p: string) => setPicked((prev) => (prev.includes(p) ? prev.filter((x) => x !== p) : [...prev, p]));

  return (
    <Stack gap="xs">
      <Group gap={6} wrap="nowrap">
        <ActionIcon variant="default" aria-label={t("Home folder")} onClick={() => setPath(null)}>
          <IconHome size={16} />
        </ActionIcon>
        <ActionIcon variant="default" aria-label={t("Parent folder")} disabled={!listing?.parent} onClick={() => listing?.parent && setPath(listing.parent)}>
          <IconArrowUp size={16} />
        </ActionIcon>
        <TextInput
          style={{ flex: 1 }}
          size="xs"
          value={typed}
          onChange={(e) => setTyped(e.currentTarget.value)}
          onKeyDown={(e) => e.key === "Enter" && setPath(typed)}
        />
      </Group>
      <ScrollArea h={340} type="auto">
        {error ? (
          <Text size="sm" c="red" p="sm">
            {error}
          </Text>
        ) : !listing ? (
          <Loader size="sm" m="sm" />
        ) : listing.dirs.length === 0 ? (
          <Text size="sm" c="dimmed" p="sm">
            {t("No folders here.")}
          </Text>
        ) : (
          listing.dirs.map((d) => (
            <Group key={d.path} gap="xs" px={4} py={3} wrap="nowrap">
              <Checkbox size="xs" checked={picked.includes(d.path)} onChange={() => toggle(d.path)} aria-label={d.name} />
              <IconFolder size={16} stroke={1.6} />
              <Text size="sm" style={{ flex: 1, cursor: "pointer" }} truncate onDoubleClick={() => setPath(d.path)} onClick={() => setPath(d.path)}>
                {d.name}
              </Text>
              {d.isRepo && (
                <Badge size="xs" variant="light">
                  git
                </Badge>
              )}
            </Group>
          ))
        )}
      </ScrollArea>
      <Group justify="space-between">
        <Text size="xs" c="dimmed">
          {t("Click a folder to open it; tick the ones to add.")}
        </Text>
        <Group gap="xs">
          <Button variant="default" onClick={() => onDone([])}>
            {t("Cancel")}
          </Button>
          {picked.length === 0 && listing && (
            <Button variant="light" onClick={() => onDone([listing.path])}>
              {t("Add this folder")}
            </Button>
          )}
          <Button disabled={picked.length === 0} onClick={() => onDone(picked)}>
            {t("Add {count}", { count: picked.length })}
          </Button>
        </Group>
      </Group>
    </Stack>
  );
}
