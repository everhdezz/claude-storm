import { useEffect, useRef, useState } from "react";
import { SESSION_DELTA, SESSION_ITEM, SESSION_TOKENS, sessionHistory } from "../../api/sessions";
import { useTauriEvent } from "../../hooks/useTauriEvent";
import type { ChatItem } from "../../types";

/** Conversation of one session: stored history plus live items, streaming text and the running turn's output tokens. */
export function useSessionChat(sessionId: string) {
  const [items, setItems] = useState<ChatItem[]>([]);
  const [streaming, setStreaming] = useState("");
  const [loading, setLoading] = useState(true);
  const [turnTokens, setTurnTokens] = useState(0);

  // Items that arrive while the history loads (likely over a remote connection) would be lost when
  // the history replaces the list; they wait here and are appended unless the history has them.
  const early = useRef<ChatItem[] | null>(null);

  useEffect(() => {
    let cancelled = false;
    setItems([]);
    setStreaming("");
    setTurnTokens(0);
    setLoading(true);
    early.current = [];
    sessionHistory(sessionId)
      .then((history) => {
        if (cancelled) return;
        const extra = early.current ?? [];
        const tail = JSON.stringify(history.slice(-extra.length));
        setItems(extra.length > 0 && tail !== JSON.stringify(extra) ? [...history, ...extra] : history);
      })
      .finally(() => {
        if (cancelled) return;
        early.current = null;
        setLoading(false);
      });
    return () => {
      cancelled = true;
    };
  }, [sessionId]);

  useTauriEvent<{ sessionId: string; item: ChatItem }>(SESSION_ITEM, (e) => {
    if (e.sessionId !== sessionId) return;
    if (early.current) {
      early.current.push(e.item);
      return;
    }
    setItems((prev) => [...prev, e.item]);
    if (e.item.kind === "prompt") setTurnTokens(0);
    if (e.item.kind === "text" || e.item.kind === "result" || e.item.kind === "toolUse") setStreaming("");
  });

  useTauriEvent<{ sessionId: string; text: string }>(SESSION_DELTA, (e) => {
    if (e.sessionId === sessionId) setStreaming((prev) => prev + e.text);
  });

  useTauriEvent<{ sessionId: string; outputTokens: number }>(SESSION_TOKENS, (e) => {
    if (e.sessionId === sessionId) setTurnTokens((prev) => prev + e.outputTokens);
  });

  return { items, streaming, loading, turnTokens };
}
