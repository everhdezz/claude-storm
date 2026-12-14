import { createContext, useContext, useEffect, useState, type AnchorHTMLAttributes, type ImgHTMLAttributes } from "react";
import { Loader, Text, UnstyledButton } from "@mantine/core";
import { IconPhotoOff } from "@tabler/icons-react";
import { defaultUrlTransform } from "react-markdown";
import { attachmentBytes, type AttachmentRef } from "../../api/sessions";
import { AttachmentViewer } from "./AttachmentViewer";
import classes from "./sessions.module.css";
import { t } from "../../i18n";

/** Chat whose Markdown is being shown, so relative image paths can be looked up in its attachments. */
export const MarkdownSession = createContext<string | null>(null);

const MIME: Record<string, string> = {
  png: "image/png",
  jpg: "image/jpeg",
  jpeg: "image/jpeg",
  gif: "image/gif",
  webp: "image/webp",
  svg: "image/svg+xml",
  bmp: "image/bmp",
  avif: "image/avif",
};

/** Web addresses the webview loads by itself; anything else is a file on the machine running Claude. */
const WEB = /^(https?:|data:|blob:)/i;

/** The file a Markdown image or link points to, read in the context of its chat. */
export function fileRef(src: string, sessionId: string | null): AttachmentRef | null {
  let path = src;
  if (/^file:\/\//i.test(path)) {
    try {
      path = decodeURIComponent(new URL(path).pathname);
    } catch {
      return null;
    }
  } else {
    try {
      path = decodeURIComponent(path);
    } catch {
      /* keep as written */
    }
  }
  if (path.startsWith("/") || /^[A-Za-z]:[\\/]/.test(path)) return { path, sessionId };
  // Relative and ~/ paths are resolved by the chat (see attachmentBytes for the attachments fallback).
  return sessionId && path ? { path, sessionId } : null;
}

/** Default URL safety, except that `file:` URLs are kept (they are read as files, never loaded). */
export function urlTransform(url: string): string {
  return /^file:\/\//i.test(url) ? url : defaultUrlTransform(url);
}

/** A link target that is a file on the machine running Claude, not a web address or an anchor. */
function isFileLink(href: string): boolean {
  if (/^file:\/\//i.test(href)) return true;
  if (!href || href.startsWith("#") || /^[a-z][a-z0-9+.-]*:/i.test(href)) return false;
  // Absolute, home or relative paths; bare relative ones only when they look like a file name.
  return /^(\/|~\/|\.\.?\/)/.test(href) || /\.[A-Za-z0-9]{1,8}$/.test(href.split(/[?#]/)[0] ?? "");
}

/** Links in Claude's Markdown: file paths open the viewer (where they can be downloaded); the rest stay links. */
export function MarkdownLink({ href, children, node: _node, ...rest }: AnchorHTMLAttributes<HTMLAnchorElement> & { node?: unknown }) {
  const sessionId = useContext(MarkdownSession);
  const [viewing, setViewing] = useState(false);
  const raw = href ?? "";
  const ref = isFileLink(raw) ? fileRef(raw, sessionId) : null;
  if (!ref) {
    return (
      <a href={href} {...rest}>
        {children}
      </a>
    );
  }
  return (
    <>
      <a
        href={raw}
        title={t("View attachment")}
        onClick={(e) => {
          e.preventDefault();
          setViewing(true);
        }}
      >
        {children}
      </a>
      {viewing && <AttachmentViewer attachment={ref} onClose={() => setViewing(false)} />}
    </>
  );
}

/**
 * An image in Claude's Markdown. Web images load directly; files (local paths, also on a remote
 * server) are read through the attachments API and shown from memory. Clicking opens the viewer.
 */
export function MarkdownImage({ src, alt, file }: ImgHTMLAttributes<HTMLImageElement> & { file?: AttachmentRef }) {
  const sessionId = useContext(MarkdownSession);
  const raw = typeof src === "string" ? src : "";
  const web = !file && WEB.test(raw);
  const ref = file ?? (web || !raw ? null : fileRef(raw, sessionId));
  const refKey = ref ? JSON.stringify(ref) : "";
  const [state, setState] = useState<{ url: string } | "loading" | "error">(web ? { url: raw } : "loading");
  const [viewing, setViewing] = useState(false);

  useEffect(() => {
    if (web) {
      setState({ url: raw });
      return;
    }
    if (!ref) {
      setState("error");
      return;
    }
    let url: string | null = null;
    let cancelled = false;
    setState("loading");
    const ext = raw.split(/[?#]/)[0]?.split(".").pop()?.toLowerCase() ?? "";
    attachmentBytes(ref)
      .then((buffer) => {
        if (cancelled) return;
        url = URL.createObjectURL(new Blob([buffer], MIME[ext] ? { type: MIME[ext] } : undefined));
        setState({ url });
      })
      .catch(() => !cancelled && setState("error"));
    return () => {
      cancelled = true;
      if (url) URL.revokeObjectURL(url);
    };
    // refKey stands for ref, which is rebuilt on every render.
  }, [raw, web, refKey, sessionId]);

  if (state === "loading") {
    return (
      <span className={classes.markdownImageNote}>
        <Loader size={10} />
      </span>
    );
  }
  if (state === "error") {
    return (
      <span className={classes.markdownImageNote} title={raw}>
        <IconPhotoOff size={13} />
        <Text span size="xs">
          {alt || raw.split(/[\\/]/).pop() || t("Image")}
        </Text>
      </span>
    );
  }
  if (web) return <img src={state.url} alt={alt ?? ""} className={classes.markdownImage} />;
  return (
    <>
      <UnstyledButton component="span" onClick={() => setViewing(true)} title={t("View attachment")} style={{ display: "inline-block", cursor: "zoom-in" }}>
        <img src={state.url} alt={alt ?? ""} className={classes.markdownImage} />
      </UnstyledButton>
      <AttachmentViewer attachment={viewing ? ref : null} onClose={() => setViewing(false)} />
    </>
  );
}
