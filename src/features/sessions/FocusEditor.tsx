import { useState } from "react";
import { createPortal } from "react-dom";
import { ActionIcon, Button, Group, Text, Tooltip } from "@mantine/core";
import { IconArrowUp, IconArrowsMinimize } from "@tabler/icons-react";
import { MarkdownInput } from "./MarkdownInput";
import { AttachmentChips } from "./AttachmentChips";
import { SEND_SHORTCUT } from "./Composer";
import classes from "./sessions.module.css";
import { t, tn } from "../../i18n";

const IS_MAC = navigator.userAgent.includes("Mac");

interface FocusEditorProps {
  initial: string;
  placeholder: string;
  disabled: boolean;
  busy: boolean;
  sending: boolean;
  /** Animating away; `onClosed` fires when it is done. */
  closing: boolean;
  attachments: string[];
  pasting: number;
  onViewAttachment: (path: string) => void;
  onRemoveAttachment: (path: string) => void;
  onChange: (text: string) => void;
  onSend: () => void;
  onMinimize: () => void;
  onClosed: () => void;
  onShiftTab: () => void;
  onPaste: (e: ClipboardEvent) => boolean;
}

/**
 * Focus mode: the prompt in a full-screen code editor, with nothing else on screen but a thin bar
 * to minimize back to the chat or send. It edits the same text as the composer.
 */
export function FocusEditor({
  initial,
  placeholder,
  disabled,
  busy,
  sending,
  closing,
  attachments,
  pasting,
  onViewAttachment,
  onRemoveAttachment,
  onChange,
  onSend,
  onMinimize,
  onClosed,
  onShiftTab,
  onPaste,
}: FocusEditorProps) {
  const [text, setText] = useState(initial);
  const lines = text === "" ? 0 : text.split("\n").length;
  const words = text.trim() === "" ? 0 : text.trim().split(/\s+/).length;

  return createPortal(
    <div
      className={classes.focusOverlay}
      data-closing={closing || undefined}
      onAnimationEnd={(e) => {
        if (closing && e.target === e.currentTarget) onClosed();
      }}
      role="dialog"
      aria-modal="true"
      aria-label={t("Focus mode")}
    >
      <div className={classes.focusBar} data-mac={IS_MAC || undefined} data-tauri-drag-region>
        <Text size="xs" c="dimmed" ff="monospace" truncate data-tauri-drag-region>
          {tn(lines, "{count} line", "{count} lines")} · {tn(words, "{count} word", "{count} words")}
        </Text>
        <Group gap={6} wrap="nowrap">
          <Tooltip label={t("Minimize (Esc)")} openDelay={300}>
            <ActionIcon variant="subtle" color="gray" size="sm" onClick={onMinimize} aria-label={t("Minimize")}>
              <IconArrowsMinimize size={15} />
            </ActionIcon>
          </Tooltip>
          <Tooltip label={busy ? t("Queue: sent when Claude finishes") : `${t("Send")} (${SEND_SHORTCUT})`} openDelay={300}>
            <Button
              size="compact-xs"
              variant={busy ? "light" : "filled"}
              rightSection={<IconArrowUp size={13} />}
              onClick={onSend}
              loading={sending}
              disabled={disabled}
            >
              {busy ? t("Queue") : t("Send")}
            </Button>
          </Tooltip>
        </Group>
      </div>
      {(attachments.length > 0 || pasting > 0) && (
        <div className={classes.focusAttachments}>
          <AttachmentChips attachments={attachments} pasting={pasting} onView={onViewAttachment} onRemove={onRemoveAttachment} />
        </div>
      )}
      <MarkdownInput
        variant="editor"
        initial={initial}
        placeholder={placeholder}
        disabled={disabled}
        autoFocus
        onChange={(value) => {
          setText(value);
          onChange(value);
        }}
        onSubmit={onSend}
        onShiftTab={onShiftTab}
        onPaste={onPaste}
        onEscape={onMinimize}
      />
    </div>,
    document.body,
  );
}
