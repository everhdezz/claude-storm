import { useEffect, useRef, useState } from "react";
import classes from "./sessions.module.css";

const MAX_SCALE = 10;
/** Zoom of a double click on an image shown whole. */
const DOUBLE_CLICK_SCALE = 2.5;

interface View {
  scale: number;
  x: number;
  y: number;
}

const WHOLE: View = { scale: 1, x: 0, y: 0 };

/** Pinch in the macOS webview (WebKit only, so not in the DOM types). */
type GestureEvent = MouseEvent & { scale: number };

/**
 * An image that zooms with a trackpad pinch (or Ctrl + wheel) around the pointer, moves with two
 * fingers or by dragging, and toggles its zoom with a double click.
 */
export function ZoomableImage({ src, alt }: { src: string; alt: string }) {
  const box = useRef<HTMLDivElement>(null);
  const img = useRef<HTMLImageElement>(null);
  const view = useRef(WHOLE);
  const [shown, setShown] = useState(WHOLE);

  useEffect(() => {
    const el = box.current;
    if (!el) return;

    /** Applies a view, keeping the image inside the box (or centered while it fits). */
    function show(next: View) {
      const scale = Math.min(MAX_SCALE, Math.max(1, next.scale));
      const maxX = Math.max(0, ((img.current?.offsetWidth ?? 0) * scale - el!.clientWidth) / 2);
      const maxY = Math.max(0, ((img.current?.offsetHeight ?? 0) * scale - el!.clientHeight) / 2);
      view.current = { scale, x: Math.min(maxX, Math.max(-maxX, next.x)), y: Math.min(maxY, Math.max(-maxY, next.y)) };
      setShown(view.current);
    }

    /** Zooms so that what is under the pointer stays there. */
    function zoomTo(target: number, at: MouseEvent) {
      const { scale: from, x, y } = view.current;
      const scale = Math.min(MAX_SCALE, Math.max(1, target));
      const rect = el!.getBoundingClientRect();
      const px = at.clientX - rect.left - rect.width / 2;
      const py = at.clientY - rect.top - rect.height / 2;
      show({ scale, x: px - ((px - x) * scale) / from, y: py - ((py - y) * scale) / from });
    }

    let pinchFrom: number | null = null;
    const onGestureStart = (e: Event) => {
      e.preventDefault();
      pinchFrom = view.current.scale;
    };
    const onGestureChange = (e: Event) => {
      e.preventDefault();
      if (pinchFrom !== null) zoomTo(pinchFrom * (e as GestureEvent).scale, e as GestureEvent);
    };
    const onGestureEnd = (e: Event) => {
      e.preventDefault();
      pinchFrom = null;
    };

    const onWheel = (e: WheelEvent) => {
      if (e.ctrlKey) {
        // Chromium reports a pinch as Ctrl + wheel.
        e.preventDefault();
        const delta = Math.max(-50, Math.min(50, e.deltaY));
        if (pinchFrom === null) zoomTo(view.current.scale * Math.exp(-delta / 100), e);
      } else if (view.current.scale > 1) {
        e.preventDefault();
        show({ ...view.current, x: view.current.x - e.deltaX, y: view.current.y - e.deltaY });
      }
    };

    let drag: { x: number; y: number } | null = null;
    const onPointerDown = (e: PointerEvent) => {
      if (e.button !== 0 || view.current.scale === 1) return;
      el.setPointerCapture(e.pointerId);
      drag = { x: e.clientX - view.current.x, y: e.clientY - view.current.y };
    };
    const onPointerMove = (e: PointerEvent) => {
      if (drag) show({ ...view.current, x: e.clientX - drag.x, y: e.clientY - drag.y });
    };
    const onPointerEnd = () => {
      drag = null;
    };
    const onDoubleClick = (e: MouseEvent) => (view.current.scale > 1 ? show(WHOLE) : zoomTo(DOUBLE_CLICK_SCALE, e));

    const resize = new ResizeObserver(() => show(view.current));
    resize.observe(el);
    // Added by hand: React's wheel listeners are passive and cannot stop the page from scrolling.
    const stop = new AbortController();
    const options = { signal: stop.signal, passive: false };
    el.addEventListener("gesturestart", onGestureStart, options);
    el.addEventListener("gesturechange", onGestureChange, options);
    el.addEventListener("gestureend", onGestureEnd, options);
    el.addEventListener("wheel", onWheel, options);
    el.addEventListener("pointerdown", onPointerDown, options);
    el.addEventListener("pointermove", onPointerMove, options);
    el.addEventListener("pointerup", onPointerEnd, options);
    el.addEventListener("pointercancel", onPointerEnd, options);
    el.addEventListener("dblclick", onDoubleClick, options);
    return () => {
      stop.abort();
      resize.disconnect();
    };
  }, []);

  return (
    <div ref={box} className={classes.zoomBox} data-zoomed={shown.scale > 1 || undefined}>
      <img
        ref={img}
        src={src}
        alt={alt}
        draggable={false}
        className={classes.attachmentImage}
        style={{ transform: `translate(${shown.x}px, ${shown.y}px) scale(${shown.scale})` }}
      />
    </div>
  );
}
