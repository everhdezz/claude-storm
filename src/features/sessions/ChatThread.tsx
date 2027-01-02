import { useEffect, useRef, useState } from "react";
import { Button, Center, Loader, ScrollArea, Text } from "@mantine/core";
import { IconArrowDown } from "@tabler/icons-react";
import { t } from "../../i18n";
import type { ChatItem, Session } from "../../types";
import { useProjectContext } from "../project/ProjectContext";
import { ApprovalPrompts } from "./ApprovalPrompts";
import { ChatItems } from "./ChatItems";
import { StickyPrompt } from "./StickyPrompt";
import { WorkingLine } from "./TurnStats";
import type { useSessionChat } from "./useSessionChat";
import classes from "./sessions.module.css";

/** Distance from the bottom, in px, that still counts as "reading the latest". */
const BOTTOM_SLACK = 80;

/** Conversation of a session with what Claude is waiting on; follows new output while the reader is at the bottom. */
export function ChatThread({ session, chat }: { session: Session; chat: ReturnType<typeof useSessionChat> }) {
  const { refreshGit } = useProjectContext();
  const { items, streaming, loading, turnTokens } = chat;
  const viewport = useRef<HTMLDivElement>(null);
  const previousStatus = useRef(session.status);
  // Follow new output only while the reader is at the bottom; scrolling up pauses it.
  const pinned = useRef(true);
  const [atBottom, setAtBottom] = useState(true);

  function scrollToBottom() {
    const el = viewport.current;
    if (el) el.scrollTop = el.scrollHeight;
    pinned.current = true;
    setAtBottom(true);
  }

  function onScroll() {
    const el = viewport.current;
    if (!el) return;
    const bottom = el.scrollHeight - el.scrollTop - el.clientHeight < BOTTOM_SLACK;
    pinned.current = bottom;
    setAtBottom(bottom);
  }

  useEffect(() => scrollToBottom(), [session.id, loading]);

  const lastKind = items[items.length - 1]?.kind;
  useEffect(() => {
    // A prompt the user just sent always brings the thread back down.
    if (pinned.current || lastKind === "prompt") scrollToBottom();
  }, [items.length, streaming, lastKind]);

  // A new question or permission opens at its top, so long question sets read from the start.
  const approvalCount = session.approvals.length;
  const previousApprovals = useRef(approvalCount);
  useEffect(() => {
    const grew = approvalCount > previousApprovals.current;
    previousApprovals.current = approvalCount;
    if (!grew || !pinned.current) return;
    const el = viewport.current;
    const cards = el?.querySelector<HTMLElement>("[data-approvals]");
    // Leave room for the sticky "last message" bar over the top of the thread.
    if (el && cards) el.scrollTop += cards.getBoundingClientRect().top - el.getBoundingClientRect().top - 52;
  }, [approvalCount]);

  useEffect(() => {
    if (previousStatus.current === "working" && session.status !== "working") refreshGit();
    previousStatus.current = session.status;
  }, [session.status, refreshGit]);

  return (
    <div className={classes.threadWrap}>
      <StickyPrompt viewport={viewport} items={items} />
      <ScrollArea style={{ flex: 1 }} viewportRef={viewport} type="auto" onScrollPositionChange={onScroll}>
        {loading ? (
          <Center py="xl">
            <Loader size="sm" />
          </Center>
        ) : (
          <ChatItems sessionId={session.id} items={items} streaming={streaming} working={session.status === "working"} />
        )}
        <ApprovalPrompts session={session} />
        {session.status === "working" && <WorkingLine since={lastPromptAt(items)} tokens={turnTokens} streaming={streaming} background={session.backgroundTasks} />}
        {session.status === "interrupted" && (
          <Text size="xs" c="yellow.4" ta="center" pb="md">
            {t("The session was interrupted. Write a message (for example “continue”) to resume it.")}
          </Text>
        )}
      </ScrollArea>
      {!atBottom && (
        <Button
          className={classes.jumpLatest}
          size="compact-xs"
          radius="xl"
          variant="default"
          leftSection={<IconArrowDown size={13} />}
          onClick={scrollToBottom}
        >
          {session.approvals.length > 0
            ? t("Claude is waiting for you")
            : session.status === "working"
              ? t("New activity")
              : t("Jump to latest")}
        </Button>
      )}
    </div>
  );
}

/** When the turn in progress started: the last prompt sent. */
function lastPromptAt(items: ChatItem[]): string | null {
  for (let i = items.length - 1; i >= 0; i--) {
    const item = items[i]!;
    if (item.kind === "prompt") return item.at;
  }
  return null;
}
