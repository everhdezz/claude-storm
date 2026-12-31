import { FILES_ARE_LOCAL } from "../../utils/machine";
import { useEffect, useState, type ReactNode } from "react";
import { Button, Center, Group, Loader, Modal, SegmentedControl, Stack, Text } from "@mantine/core";
import { IconDownload, IconFileOff, IconFolderOpen, IconMusic } from "@tabler/icons-react";
import { revealItemInDir } from "@tauri-apps/plugin-opener";
import { attachmentBytes, attachmentPath, type AttachmentRef } from "../../api/sessions";
import { notifyError } from "../../hooks/notify";
import { t } from "../../i18n";
import { CopyablePre } from "./CopyablePre";
import { downloadAttachment } from "./download";
import { Markdown } from "./Markdown";
import { MarkdownSession } from "./MarkdownImage";
import { OpenAttachment } from "./openAttachment";
import { ZoomableImage } from "./ZoomableImage";
import classes from "./sessions.module.css";

const IMAGE: Record<string, string> = {
  png: "image/png",
  jpg: "image/jpeg",
  jpeg: "image/jpeg",
  gif: "image/gif",
  webp: "image/webp",
  svg: "image/svg+xml",
  bmp: "image/bmp",
  heic: "image/heic",
  tif: "image/tiff",
  tiff: "image/tiff",
};

const AUDIO: Record<string, string> = {
  mp3: "audio/mpeg",
  wav: "audio/wav",
  m4a: "audio/mp4",
  aac: "audio/aac",
  flac: "audio/flac",
  ogg: "audio/ogg",
  oga: "audio/ogg",
  opus: "audio/ogg",
};

const VIDEO: Record<string, string> = {
  mp4: "video/mp4",
  m4v: "video/mp4",
  mov: "video/quicktime",
  webm: "video/webm",
};

/** Markdown files, shown rendered (with a switch to their source). */
const MARKDOWN = new Set(["md", "markdown", "mdx"]);

/** Files that are never text nor previewable: not read at all, just offered for download. */
const BINARY = /\.(zip|gz|tgz|bz2|xz|7z|rar|tar|dmg|pkg|iso|exe|msi|apk|ipa|app|jar|docx?|xlsx?|pptx?|odt|ods|key|numbers|pages|avi|mkv|wmv|flv|wma|psd|ai|sketch|fig|ttf|otf|woff2?|sqlite|db|bin|so|dylib|wasm)$/i;

/** Largest text shown; longer files are cut. */
const MAX_TEXT = 400_000;

type Preview =
  | { kind: "loading" }
  | { kind: "image" | "pdf" | "audio" | "video"; url: string }
  | { kind: "text" | "markdown"; text: string; cut: boolean }
  | { kind: "none"; reason: string };

/** Name shown for an attachment. */
export function attachmentName(ref: AttachmentRef): string {
  return "path" in ref ? (ref.path.split(/[\\/]/).pop() ?? ref.path) : ref.name;
}

/**
 * One viewer for everything inside. It lives above the messages, which come and go while Claude
 * works, so an open file stays open. `children` must not depend on what is being viewed.
 */
export function AttachmentViewerProvider({ children }: { children: ReactNode }) {
  const [viewing, setViewing] = useState<AttachmentRef | null>(null);
  return (
    <OpenAttachment.Provider value={setViewing}>
      {children}
      <AttachmentViewer attachment={viewing} onClose={() => setViewing(null)} />
    </OpenAttachment.Provider>
  );
}

/** Shows what an attachment contains: images, PDFs, audio, video, Markdown and text files; anything else can be downloaded or opened in Finder. */
export function AttachmentViewer({ attachment, onClose }: { attachment: AttachmentRef | null; onClose: () => void }) {
  const [preview, setPreview] = useState<Preview>({ kind: "loading" });
  const [markdownView, setMarkdownView] = useState<"rendered" | "source">("rendered");
  const name = attachment ? attachmentName(attachment) : "";
  const attachmentKey = attachment ? JSON.stringify(attachment) : "";

  useEffect(() => {
    if (!attachment) return;
    let url: string | null = null;
    let cancelled = false;
    if (BINARY.test(name)) {
      setPreview({ kind: "none", reason: t("This type of file cannot be previewed.") });
      return;
    }
    setPreview({ kind: "loading" });
    setMarkdownView("rendered");
    const ext = name.split(".").pop()?.toLowerCase() ?? "";
    const media = AUDIO[ext] ? "audio" : VIDEO[ext] ? "video" : null;
    // Audio and video may be as large as a download (shared files are capped the same way).
    attachmentBytes(attachment, media !== null)
      .then((buffer) => {
        if (cancelled) return;
        const mime = IMAGE[ext] ?? AUDIO[ext] ?? VIDEO[ext] ?? (ext === "pdf" ? "application/pdf" : null);
        if (mime) {
          url = URL.createObjectURL(new Blob([buffer], { type: mime }));
          setPreview({ kind: media ?? (ext === "pdf" ? "pdf" : "image"), url });
          return;
        }
        const bytes = new Uint8Array(buffer);
        // NUL bytes in the first few KB: a binary file (zip, docx, xlsx…).
        if (bytes.subarray(0, 8000).includes(0)) {
          setPreview({ kind: "none", reason: t("This type of file cannot be previewed.") });
          return;
        }
        const text = new TextDecoder("utf-8").decode(bytes.subarray(0, MAX_TEXT));
        setPreview({ kind: MARKDOWN.has(ext) ? "markdown" : "text", text, cut: bytes.length > MAX_TEXT });
      })
      .catch((err: Error) => !cancelled && setPreview({ kind: "none", reason: err.message }));
    return () => {
      cancelled = true;
      if (url) URL.revokeObjectURL(url);
    };
    // attachmentKey stands for attachment, which callers may rebuild on every render: loading again
    // would restart a video each time Claude writes a word.
  }, [attachmentKey]);

  /** The webview cannot play this audio or video format. */
  function unplayable() {
    setPreview({ kind: "none", reason: t("This format cannot be played here.") });
  }

  async function reveal() {
    if (!attachment) return;
    try {
      await revealItemInDir(await attachmentPath(attachment));
    } catch (err) {
      notifyError(err, t("Could not show the file"));
    }
  }

  return (
    <Modal
      opened={attachment !== null}
      onClose={onClose}
      size="80%"
      centered
      // Above the focus editor (z-index 300), where attachments can be opened too.
      zIndex={400}
      title={
        <Text fw={600} truncate maw="60vw">
          {name}
        </Text>
      }
    >
      <Stack gap="sm">
        <div className={classes.attachmentPreview}>
          {preview.kind === "loading" && (
            <Center py="xl">
              <Loader size="sm" />
            </Center>
          )}
          {preview.kind === "image" && <ZoomableImage key={preview.url} src={preview.url} alt={name} />}
          {preview.kind === "pdf" && <iframe src={preview.url} title={name} className={classes.attachmentPdf} />}
          {preview.kind === "video" && <video src={preview.url} controls autoPlay playsInline className={classes.attachmentVideo} onError={unplayable} />}
          {preview.kind === "audio" && (
            <Stack align="center" gap="md" py="lg" className={classes.attachmentAudio}>
              <IconMusic size={44} stroke={1.4} color="var(--mantine-color-indigo-4)" />
              <Text size="sm" fw={500} ta="center" truncate maw="100%">
                {name}
              </Text>
              <audio src={preview.url} controls autoPlay onError={unplayable} />
            </Stack>
          )}
          {(preview.kind === "text" || preview.kind === "markdown") && (
            <>
              {preview.kind === "markdown" && (
                <SegmentedControl
                  size="xs"
                  mb="xs"
                  value={markdownView}
                  onChange={(v) => setMarkdownView(v as "rendered" | "source")}
                  data={[
                    { value: "rendered", label: t("Preview") },
                    { value: "source", label: t("Source") },
                  ]}
                />
              )}
              {preview.kind === "markdown" && markdownView === "rendered" ? (
                <div className={classes.attachmentMarkdown}>
                  <MarkdownSession.Provider value={attachment?.sessionId ?? null}>
                    <AttachmentViewerProvider>
                      <Markdown text={preview.text} />
                    </AttachmentViewerProvider>
                  </MarkdownSession.Provider>
                </div>
              ) : (
                <CopyablePre className={`${classes.code} selectable`} style={{ maxHeight: "65vh" }}>
                  {preview.text}
                </CopyablePre>
              )}
              {preview.cut && (
                <Text size="xs" c="dimmed" mt={4}>
                  {t("The file is long; only its beginning is shown.")}
                </Text>
              )}
            </>
          )}
          {preview.kind === "none" && (
            <Stack align="center" gap={6} py="xl">
              <IconFileOff size={28} color="var(--mantine-color-dimmed)" />
              <Text size="sm" c="dimmed" ta="center">
                {preview.reason}
              </Text>
            </Stack>
          )}
        </div>
        <Group justify="flex-end" gap="xs">
          {FILES_ARE_LOCAL && (
            <Button size="xs" variant="default" leftSection={<IconFolderOpen size={14} />} onClick={reveal}>
              {t("Show in Finder")}
            </Button>
          )}
          <Button
            size="xs"
            // The only way to open what cannot be previewed: make it stand out.
            variant={preview.kind === "none" ? "filled" : "default"}
            leftSection={<IconDownload size={14} />}
            onClick={() => attachment && void downloadAttachment(attachment, name)}
          >
            {t("Download")}
          </Button>
        </Group>
      </Stack>
    </Modal>
  );
}
