import { createContext, useContext, useEffect, useRef, useState, type AnchorHTMLAttributes, type ImgHTMLAttributes, type RefObject } from "react";
import { Loader, Text, UnstyledButton } from "@mantine/core";
import { IconPhoto, IconPhotoOff } from "@tabler/icons-react";
import { defaultUrlTransform } from "react-markdown";
import { attachmentBytes, type AttachmentRef } from "../../api/sessions";
import { useOpenAttachment } from "./openAttachment";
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
  const openAttachment = useOpenAttachment();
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
    <a
      href={raw}
      title={t("View attachment")}
      onClick={(e) => {
        e.preventDefault();
        openAttachment(ref);
      }}
    >
      {children}
    </a>
  );
}

/** How far from the visible part of the chat an image starts loading. */
const LOAD_MARGIN = "300px 0px";

/** True from the moment the element first comes near the visible part of its scroll area. */
function useNearView(target: RefObject<HTMLElement | null>): boolean {
  const [near, setNear] = useState(false);
  useEffect(() => {
    const el = target.current;
    if (!el || near) return;
    const observer = new IntersectionObserver((entries) => entries.some((e) => e.isIntersecting) && setNear(true), {
      // The margin only counts for the scroll area itself, so it must be the root.
      root: el.closest(".mantine-ScrollArea-viewport"),
      rootMargin: LOAD_MARGIN,
    });
    observer.observe(el);
    return () => observer.disconnect();
  }, [target, near]);
  return near;
}

/**
 * An image in Claude's Markdown. Web images load directly; files (local paths, also on a remote
 * server) are read through the attachments API and shown from memory. Nothing is read until the
 * image is about to be seen, and in the chat its frame has a fixed height (see `.markdownFrame`), so
 * the thread never moves. Clicking a file opens the viewer.
 */
export function MarkdownImage({ src, alt, file }: ImgHTMLAttributes<HTMLImageElement> & { file?: AttachmentRef }) {
  const sessionId = useContext(MarkdownSession);
  const raw = typeof src === "string" ? src : "";
  const web = !file && WEB.test(raw);
  const ref = file ?? (web || !raw ? null : fileRef(raw, sessionId));
  const refKey = ref ? JSON.stringify(ref) : "";
  const [state, setState] = useState<{ url: string } | "loading" | "error">(web ? { url: raw } : "loading");
  const openAttachment = useOpenAttachment();
  const frame = useRef<HTMLSpanElement>(null);
  const near = useNearView(frame);

  useEffect(() => {
    if (web) {
      setState({ url: raw });
      return;
    }
    if (!ref) {
      setState("error");
      return;
    }
    setState("loading");
    if (!near) return;
    let url: string | null = null;
    let cancelled = false;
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
  }, [raw, web, refKey, sessionId, near]);

  let content;
  if (state === "loading") {
    content = <span className={classes.markdownImageNote}>{near ? <Loader size={10} /> : <IconPhoto size={13} />}</span>;
  } else if (state === "error") {
    content = (
      <span className={classes.markdownImageNote} title={raw}>
        <IconPhotoOff size={13} />
        <Text span size="xs">
          {alt || raw.split(/[\\/]/).pop() || t("Image")}
        </Text>
      </span>
    );
  } else if (web || !ref) {
    content = <img src={state.url} alt={alt ?? ""} loading="lazy" className={classes.markdownImage} />;
  } else {
    content = (
      <UnstyledButton component="span" className={classes.markdownImageButton} onClick={() => openAttachment(ref)} title={t("View attachment")}>
        <img src={state.url} alt={alt ?? ""} className={classes.markdownImage} />
      </UnstyledButton>
    );
  }
  return (
    <span ref={frame} className={classes.markdownFrame}>
      {content}
    </span>
  );
}
