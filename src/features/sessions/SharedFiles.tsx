import { useState } from "react";
import { ActionIcon, Group, Text, Tooltip, UnstyledButton } from "@mantine/core";
import { IconDownload, IconEye, IconFile, IconFileTypePdf, IconFileZip, IconPhoto } from "@tabler/icons-react";
import type { ChatItem } from "../../types";
import { AttachmentViewer } from "./AttachmentViewer";
import { MarkdownImage } from "./MarkdownImage";
import { downloadAttachment } from "./download";
import classes from "./sessions.module.css";
import { t } from "../../i18n";

type ToolUse = Extract<ChatItem, { kind: "toolUse" }>;
type ToolResult = Extract<ChatItem, { kind: "toolResult" }>;

/** Name of the ClaudeStorm tool Claude hands files over with. */
const SHARE_TOOL = "mcp__ClaudeStorm__file_share";

export interface SharedFile {
  name: string;
  size: number | null;
}

const IMAGE = /\.(png|jpe?g|gif|webp|svg|bmp|avif)$/i;

/** Files Claude handed over in these tool calls (the ones that worked). */
export function sharedFiles(uses: ToolUse[], results: Map<string, ToolResult>): SharedFile[] {
  const files: SharedFile[] = [];
  for (const use of uses) {
    if (use.name !== SHARE_TOOL) continue;
    const result = results.get(use.id);
    if (!result || result.isError) continue;
    try {
      const parsed = JSON.parse(result.content) as { name?: unknown; size?: unknown };
      if (typeof parsed.name === "string" && !files.some((f) => f.name === parsed.name)) {
        files.push({ name: parsed.name, size: typeof parsed.size === "number" ? parsed.size : null });
      }
    } catch {
      /* not the tool's JSON: nothing to show */
    }
  }
  return files;
}

/** "1.2 MB" */
function formatSize(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  const units = ["KB", "MB", "GB"];
  let value = bytes / 1024;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit++;
  }
  return `${value < 10 ? value.toFixed(1) : Math.round(value)} ${units[unit]}`;
}

function fileIcon(name: string) {
  if (IMAGE.test(name)) return IconPhoto;
  if (/\.pdf$/i.test(name)) return IconFileTypePdf;
  if (/\.(zip|gz|tgz|7z|rar|tar)$/i.test(name)) return IconFileZip;
  return IconFile;
}

/** The files Claude handed over in a turn, each with View and Download (images also as a preview). */
export function SharedFiles({ sessionId, files }: { sessionId: string; files: SharedFile[] }) {
  const [viewing, setViewing] = useState<string | null>(null);
  return (
    <div className={classes.sharedFiles}>
      {files.map((file) => {
        const Icon = fileIcon(file.name);
        const ref = { sessionId, name: file.name };
        return (
          <div key={file.name} className={classes.sharedFile}>
            {IMAGE.test(file.name) && <MarkdownImage src={file.name} alt={file.name} file={ref} />}
            <Group gap={8} wrap="nowrap">
              <Icon size={16} style={{ flexShrink: 0 }} />
              <UnstyledButton onClick={() => setViewing(file.name)} style={{ minWidth: 0, flex: 1 }} title={t("View attachment")}>
                <Text size="sm" truncate>
                  {file.name}
                </Text>
              </UnstyledButton>
              {file.size !== null && (
                <Text size="xs" c="dimmed" style={{ flexShrink: 0 }}>
                  {formatSize(file.size)}
                </Text>
              )}
              <Tooltip label={t("View")} openDelay={300}>
                <ActionIcon variant="subtle" color="gray" size="sm" onClick={() => setViewing(file.name)} aria-label={t("View")}>
                  <IconEye size={15} />
                </ActionIcon>
              </Tooltip>
              <Tooltip label={t("Download")} openDelay={300}>
                <ActionIcon variant="subtle" color="gray" size="sm" onClick={() => void downloadAttachment(ref, file.name)} aria-label={t("Download")}>
                  <IconDownload size={15} />
                </ActionIcon>
              </Tooltip>
            </Group>
          </div>
        );
      })}
      <AttachmentViewer attachment={viewing ? { sessionId, name: viewing } : null} onClose={() => setViewing(null)} />
    </div>
  );
}
