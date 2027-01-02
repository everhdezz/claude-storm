import { isRemoteWindow } from "../../api/tauri";
import { uploadToServer } from "../../api/remote";
import { useEffect, useRef, useState } from "react";
import { ActionIcon, Group, Menu, Text, Tooltip, UnstyledButton } from "@mantine/core";
import {
  IconArrowUp,
  IconArrowsMaximize,
  IconCheck,
  IconChevronDown,
  IconCpu,
  IconFileUpload,
  IconLock,
  IconPaperclip,
  IconPlayerStopFilled,
  IconPlayerTrackNextFilled,
} from "@tabler/icons-react";
import { open } from "@tauri-apps/plugin-dialog";
import { modelLabel, PERMISSION_OPTIONS, savePastedFile } from "../../api/sessions";
import { notifyError } from "../../hooks/notify";
import { defaultModelFor, modelOptions } from "../../api/settings";
import type { ClaudeAccount } from "../../types";
import { useProjectContext } from "../project/ProjectContext";
import { AccountLink } from "../settings/AccountLink";
import classes from "./sessions.module.css";
import { useFileDrop } from "./useFileDrop";
import { loadDraft, saveDraft } from "./drafts";
import { MarkdownInput, type MarkdownInputHandle } from "./MarkdownInput";
import { AttachmentViewer } from "./AttachmentViewer";
import { AttachmentChips } from "./AttachmentChips";
import { FocusEditor } from "./FocusEditor";
import { t } from "../../i18n";

interface ComposerProps {
  placeholder: string;
  /** Where the unsent text and attachments are kept while the user is elsewhere. */
  draftKey: string;
  /** Model picked for the chat (null: the account/app default); it stays until changed, like `/model`. */
  model: string | null;
  onModelChange: (model: string | null) => void;
  /** Claude Code permission mode; shown next to the model and cycled with Shift+Tab. */
  permissionMode: string;
  onPermissionModeChange: (mode: string) => void;
  /**
   * The chat's own Claude account, fixed once the chat exists (null: it no longer exists). Left
   * undefined for a new chat, which takes the project's account and lets the user change it.
   */
  lockedAccount?: ClaudeAccount | null;
  /** False where "plan only" makes no sense (a plan that has to be implemented). */
  canOnlyPlan?: boolean;
  busy?: boolean;
  autoFocus?: boolean;
  /** Resolves false when nothing was sent, so the text stays in the box. */
  onSend: (prompt: string, model: string | null, attachments: string[]) => Promise<boolean | void>;
  onStop?: () => void;
  /** Puts text back in the box (e.g. a queued message being edited); `seq` changes on every request. */
  injected?: { text: string; seq: number } | null;
}

const isMac = typeof navigator !== "undefined" && /Mac|iPhone|iPad/.test(navigator.platform);
/** Shortcut that sends, as shown to the user. */
export const SEND_SHORTCUT = isMac ? "⌘+Enter" : "Ctrl+Enter";
/** Shortcut that opens the focus editor, as shown to the user. */
const FOCUS_SHORTCUT = isMac ? "⌘+Shift+F" : "Ctrl+Shift+F";

/**
 * Prompt box with the chat's account, model and permission mode. Enter starts a new line and
 * Cmd/Ctrl+Enter sends; the text is Markdown, formatted as it is typed. Unsent text is kept per chat.
 */
export function Composer({
  placeholder,
  draftKey,
  model,
  onModelChange,
  permissionMode,
  onPermissionModeChange,
  lockedAccount,
  canOnlyPlan = true,
  busy = false,
  autoFocus,
  onSend,
  onStop,
  injected,
}: ComposerProps) {
  const { account: projectAccount, settings } = useProjectContext();
  const locked = lockedAccount !== undefined;
  const account = locked ? lockedAccount : projectAccount;
  const modes = PERMISSION_OPTIONS.filter((o) => canOnlyPlan || o.value !== "plan");
  const effectiveDefault = defaultModelFor(account, settings);
  const blocked = !account;
  const [draft] = useState(() => loadDraft(draftKey));
  const [text, setText] = useState(draft.text);
  const [attachments, setAttachments] = useState<string[]>(draft.attachments);
  const [sending, setSending] = useState(false);
  const editor = useRef<MarkdownInputHandle>(null);
  const dragging = useFileDrop(!blocked, addLocalFiles);
  const [pasting, setPasting] = useState(0);
  const [viewing, setViewing] = useState<string | null>(null);
  /** Focus mode: "closing" while its overlay animates away. */
  const [focus, setFocus] = useState<"closed" | "open" | "closing">("closed");

  useEffect(() => {
    if (injected) editor.current?.setText(injected.text);
  }, [injected]);

  useEffect(() => saveDraft(draftKey, { text, attachments }), [draftKey, text, attachments]);

  function addFiles(paths: string[]) {
    setAttachments((prev) => [...prev, ...paths.filter((p) => !prev.includes(p))]);
  }

  /** Attaches files of this machine; in a remote project they are first copied to the server. */
  async function addLocalFiles(paths: string[]) {
    if (!isRemoteWindow()) return addFiles(paths);
    setPasting((n) => n + paths.length);
    try {
      addFiles(await uploadToServer(paths));
    } catch (err) {
      notifyError(err, t("Could not send the files to the server"));
    } finally {
      setPasting((n) => n - paths.length);
    }
  }

  /** Attaches files from the clipboard (Finder copies, screenshots); plain text pastes normally. */
  function onPaste(e: ClipboardEvent): boolean {
    if (blocked || !e.clipboardData) return false;
    const data = e.clipboardData;
    const fileUrls = data
      .getData("text/uri-list")
      .split(/\r?\n/)
      .filter((l) => l.startsWith("file://"));
    const files = Array.from(data.files);
    // Office apps put a rendered "image.png" next to copied text; then the text is what was meant.
    const onlyRendering = files.length > 0 && files.every((f) => /^image\.\w+$/.test(f.name)) && data.getData("text/plain").trim() !== "";
    if (fileUrls.length === 0 && (files.length === 0 || onlyRendering)) return false;
    e.preventDefault();
    if (fileUrls.length > 0) {
      void addLocalFiles(fileUrls.map((u) => decodeURIComponent(new URL(u).pathname)));
      return true;
    }
    void pasteFiles(files);
    return true;
  }

  async function pasteFiles(files: File[]) {
    setPasting((n) => n + files.length);
    const stamp = new Date().toTimeString().slice(0, 8).replace(/:/g, "");
    for (const [i, file] of files.entries()) {
      // Screenshots arrive as "image.png"; give them a readable, unique name.
      const name = /^image\.\w+$/.test(file.name) ? `${t("screenshot")}-${stamp}${files.length > 1 ? `-${i + 1}` : ""}.${file.name.split(".").pop()}` : file.name;
      try {
        addFiles([await savePastedFile(file, name)]);
      } catch (err) {
        notifyError(err, t("Could not paste {name}", { name }));
      } finally {
        setPasting((n) => n - 1);
      }
    }
  }

  async function pickFiles() {
    const picked = await open({ multiple: true, directory: false, title: t("Attach documents") });
    if (Array.isArray(picked)) void addLocalFiles(picked);
    else if (typeof picked === "string") void addLocalFiles([picked]);
  }

  async function submit() {
    const prompt = text.trim();
    if ((!prompt && attachments.length === 0) || blocked || pasting > 0 || sending) return;
    setSending(true);
    try {
      const sent = await onSend(prompt, model, attachments);
      if (sent === false) return;
      editor.current?.setText("");
      setText("");
      setAttachments([]);
    } finally {
      setSending(false);
    }
  }

  function removeAttachment(path: string) {
    setAttachments((prev) => prev.filter((p) => p !== path));
  }

  /** Back from focus mode: the inline box takes the text written there. */
  function minimize() {
    editor.current?.setText(text);
    setFocus((f) => (f === "open" ? "closing" : f));
  }

  /** Sending from focus mode closes it right away; if the send fails the text stays in the composer. */
  function sendFromFocus() {
    if ((!text.trim() && attachments.length === 0) || blocked || pasting > 0 || sending) return;
    minimize();
    void submit();
  }

  return (
    <form
      onSubmit={(e) => {
        e.preventDefault();
        void submit();
      }}
    >
      <div className={classes.composer} data-dragging={dragging || undefined}>
        <Tooltip label={`${t("Focus mode")} (${FOCUS_SHORTCUT})`} openDelay={300}>
          <ActionIcon
            className={classes.focusToggle}
            variant="subtle"
            color="gray"
            size="sm"
            onClick={() => setFocus("open")}
            disabled={blocked}
            aria-label={t("Focus mode")}
          >
            <IconArrowsMaximize size={14} />
          </ActionIcon>
        </Tooltip>
        {dragging && (
          <div className={classes.dropOverlay}>
            <IconFileUpload size={22} />
            <Text size="sm">{t("Drop the documents to attach them")}</Text>
          </div>
        )}
        {(attachments.length > 0 || pasting > 0) && (
          <Group gap={6} mb={6}>
            <AttachmentChips attachments={attachments} pasting={pasting} onView={setViewing} onRemove={removeAttachment} />
          </Group>
        )}
        <MarkdownInput
          ref={editor}
          initial={draft.text}
          disabled={blocked}
          placeholder={blocked ? t("Pick a Claude account for this project before chatting.") : placeholder}
          autoFocus={autoFocus}
          onChange={setText}
          onSubmit={() => void submit()}
          onShiftTab={() => onPermissionModeChange(nextPermissionMode(permissionMode, modes))}
          onPaste={onPaste}
          onExpand={() => setFocus("open")}
        />
        <Group justify="space-between" gap="xs" wrap="nowrap">
          <Group gap="sm" wrap="nowrap" miw={0}>
            <Tooltip label={t("Attach documents (or drag or paste them here)")} openDelay={300}>
              <ActionIcon variant="subtle" color="gray" onClick={pickFiles} disabled={blocked} aria-label={t("Attach documents")}>
                <IconPaperclip size={16} />
              </ActionIcon>
            </Tooltip>
            <Text size="xs" c="dimmed" truncate>
              {t("Enter: new line · {shortcut}: send", { shortcut: SEND_SHORTCUT })}
            </Text>
          </Group>
          <Group gap={6} wrap="nowrap">
            {busy && onStop && (
              <Tooltip label={t("Stop")}>
                <ActionIcon radius="xl" color="red" variant="filled" onClick={onStop} aria-label={t("Stop")}>
                  <IconPlayerStopFilled size={14} />
                </ActionIcon>
              </Tooltip>
            )}
            <Tooltip label={busy ? t("Queue: sent when Claude finishes") : `${t("Send")} (${SEND_SHORTCUT})`}>
              <ActionIcon
                type="submit"
                radius="xl"
                variant={busy ? "light" : "filled"}
                disabled={blocked || pasting > 0}
                loading={sending}
                aria-label={busy ? t("Queue") : t("Send")}
              >
                <IconArrowUp size={16} />
              </ActionIcon>
            </Tooltip>
          </Group>
        </Group>
      </div>
      {focus !== "closed" && (
        <FocusEditor
          initial={text}
          placeholder={placeholder}
          disabled={blocked}
          busy={busy}
          sending={sending}
          closing={focus === "closing"}
          attachments={attachments}
          pasting={pasting}
          onViewAttachment={setViewing}
          onRemoveAttachment={removeAttachment}
          onChange={setText}
          onSend={sendFromFocus}
          onMinimize={minimize}
          onClosed={() => setFocus("closed")}
          onShiftTab={() => onPermissionModeChange(nextPermissionMode(permissionMode, modes))}
          onPaste={onPaste}
        />
      )}
      <AttachmentViewer attachment={viewing ? { path: viewing } : null} onClose={() => setViewing(null)} />
      <Group gap={4} mt={6} px={4} wrap="nowrap">
        <ModelPicker
          value={model}
          defaultLabel={modelLabel(effectiveDefault, settings.catalog)}
          options={modelOptions(settings.catalog)}
          disabled={blocked}
          onChange={onModelChange}
        />
        <PermissionPicker value={permissionMode} modes={modes} disabled={blocked} onChange={onPermissionModeChange} />
        <div style={{ flex: 1 }} />
        {locked ? <LockedAccount account={lockedAccount} /> : <AccountLink />}
      </Group>
    </form>
  );
}

/** The chat's account, read-only: switching accounts in the middle of a conversation breaks it. */
function LockedAccount({ account }: { account: ClaudeAccount | null }) {
  return (
    <Tooltip
      multiline
      w={280}
      label={
        account
          ? t("This chat always uses this Claude account. To use another one, start a new chat.")
          : t("This chat's Claude account no longer exists. Start a new chat with another account.")
      }
    >
      <Text size="xs" c={account ? "dimmed" : "yellow.5"} style={{ display: "inline-flex", alignItems: "center", gap: 4 }}>
        <IconLock size={11} />
        {account ? account.alias : t("Account removed")}
      </Text>
    </Tooltip>
  );
}

interface ModelPickerProps {
  value: string | null;
  defaultLabel: string;
  options: { value: string; label: string }[];
  disabled: boolean;
  onChange: (value: string | null) => void;
}

/** Dropdown with the chat's model; "Por defecto" follows the account/app default. */
function ModelPicker({ value, defaultLabel, options, disabled, onChange }: ModelPickerProps) {
  const current = options.find((o) => o.value === value);
  const check = (on: boolean) => (on ? <IconCheck size={14} /> : <span style={{ width: 14 }} />);
  return (
    <Menu position="top-start" withinPortal shadow="md" width={240}>
      <Menu.Target>
        <UnstyledButton className={classes.modelPicker} disabled={disabled} aria-label={t("Model for this chat")}>
          <IconCpu size={14} />
          <Text size="xs" fw={current ? 600 : 400} c={current ? "gray.2" : undefined}>
            {current ? current.label : defaultLabel}
          </Text>
          <IconChevronDown size={12} />
        </UnstyledButton>
      </Menu.Target>
      <Menu.Dropdown>
        <Menu.Label>{t("Model for this chat")}</Menu.Label>
        <Menu.Item leftSection={check(!current)} onClick={() => onChange(null)} rightSection={<Text size="xs" c="dimmed">{defaultLabel}</Text>}>
          {t("Default")}
        </Menu.Item>
        <Menu.Divider />
        {options.map((o) => (
          <Menu.Item key={o.value} leftSection={check(o.value === value)} onClick={() => onChange(o.value)}>
            {o.label}
          </Menu.Item>
        ))}
      </Menu.Dropdown>
    </Menu>
  );
}

/** The mode after `mode` in Claude Code's Shift+Tab cycle. */
function nextPermissionMode(mode: string, modes: typeof PERMISSION_OPTIONS): string {
  const i = modes.findIndex((o) => o.value === mode);
  return modes[(i + 1) % modes.length]?.value ?? mode;
}

interface PermissionPickerProps {
  value: string;
  modes: typeof PERMISSION_OPTIONS;
  disabled: boolean;
  onChange: (value: string) => void;
}

/** "⏵⏵ Auto mode on"-style switch for the session's permission mode, like Claude Code's footer. */
function PermissionPicker({ value, modes, disabled, onChange }: PermissionPickerProps) {
  const current = PERMISSION_OPTIONS.find((o) => o.value === value) ?? { value, label: value, description: "", color: "gray" };
  const check = (on: boolean) => (on ? <IconCheck size={14} /> : <span style={{ width: 14 }} />);
  return (
    <Menu position="top-start" withinPortal shadow="md" width={300}>
      <Menu.Target>
        <Tooltip label={t("Permission mode (Shift+Tab to switch)")} openDelay={400}>
          <UnstyledButton className={classes.modelPicker} disabled={disabled} aria-label={t("Permission mode")}>
            <IconPlayerTrackNextFilled size={12} color={`var(--mantine-color-${current.color}-4)`} />
            <Text size="xs" fw={600} c={`${current.color}.4`}>
              {t("{mode} on", { mode: current.label })}
            </Text>
            <IconChevronDown size={12} />
          </UnstyledButton>
        </Tooltip>
      </Menu.Target>
      <Menu.Dropdown>
        <Menu.Label>{t("Permission mode · applies from the next message")}</Menu.Label>
        {modes.map((o) => (
          <Menu.Item key={o.value} leftSection={check(o.value === current.value)} onClick={() => onChange(o.value)}>
            <Text size="sm" c={`${o.color}.4`} fw={600}>
              {o.label}
            </Text>
            <Text size="xs" c="dimmed">
              {o.description}
            </Text>
          </Menu.Item>
        ))}
      </Menu.Dropdown>
    </Menu>
  );
}
