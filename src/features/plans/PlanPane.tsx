import { useState } from "react";
import { ActionIcon, Group, ScrollArea, SegmentedControl, Text, Tooltip } from "@mantine/core";
import { IconArrowLeft, IconFileDiff, IconX } from "@tabler/icons-react";
import { hasWorktree } from "../../api/sessions";
import { t } from "../../i18n";
import type { PlanTask, Session } from "../../types";
import { useProjectContext } from "../project/ProjectContext";
import { ChatThread } from "../sessions/ChatThread";
import { DiffModal } from "../sessions/DiffModal";
import { ServeBanner } from "../sessions/ServeBanner";
import { useSessionChat } from "../sessions/useSessionChat";
import { WorktreeActions } from "../sessions/WorktreeActions";
import { planLabel } from "./groups";
import { PlanButtons, PlanIcon, PlanMenu, PlanStatus } from "./PlanActions";
import { PlanDetails } from "./PlanDetails";
import classes from "./plans.module.css";

type View = "activity" | "plan";

/**
 * A plan inside the chat it belongs to: what the Claude that runs it is doing, and the plan itself.
 * It has no text box: the chat's own one writes to it.
 */
export function PlanPane({ plan, narrow, width }: { plan: PlanTask; narrow: boolean; width: number }) {
  const { sessions, project, closePlan } = useProjectContext();
  const [picked, setPicked] = useState<View | null>(null);
  const [diffOpen, setDiffOpen] = useState(false);
  const session = sessions.find((s) => s.id === plan.sessionId);
  // Until the user picks one, it follows the plan: its text while it waits, then the work.
  const view: View = session ? (picked ?? "activity") : "plan";
  const close = () => closePlan(plan.originSessionId);
  const repos = project.repos.filter((r) => plan.repoIds.includes(r.id)).map((r) => r.name);
  const place = plan.place && (plan.place === "worktree" ? "worktree" : t("project folder"));

  return (
    <section className={classes.pane} data-narrow={narrow || undefined} style={narrow ? undefined : { width }} aria-label={plan.title}>
      <div className={classes.paneHeader}>
        <Group gap={8} wrap="nowrap">
          {narrow && (
            <ActionIcon variant="subtle" color="gray" size="sm" onClick={close} aria-label={t("Back to the chat")}>
              <IconArrowLeft size={16} />
            </ActionIcon>
          )}
          <PlanIcon plan={plan} size={16} />
          <Text size="sm" fw={600} truncate style={{ flex: 1 }} title={plan.title}>
            {plan.title}
          </Text>
          {session && hasWorktree(session) && <WorktreeActions session={session} />}
          {session && (
            <Tooltip label={t("View changes")}>
              <ActionIcon variant="subtle" color="gray" size="sm" onClick={() => setDiffOpen(true)} aria-label={t("View changes")}>
                <IconFileDiff size={16} />
              </ActionIcon>
            </Tooltip>
          )}
          <PlanMenu plan={plan} session={session} />
          {!narrow && (
            <ActionIcon variant="subtle" color="gray" size="sm" onClick={close} aria-label={t("Close")}>
              <IconX size={15} />
            </ActionIcon>
          )}
        </Group>
        <Group gap={8} wrap="nowrap" mt={4} justify="space-between">
          <Text size="xs" c="dimmed" truncate>
            {[planLabel(plan, sessions), repos.join(", "), place].filter(Boolean).join(" · ")}
          </Text>
          {session && (
            <SegmentedControl
              size="xs"
              value={view}
              onChange={(v) => setPicked(v as View)}
              data={[
                { value: "activity", label: t("Activity") },
                { value: "plan", label: t("Plan") },
              ]}
            />
          )}
        </Group>
        <PlanStatus plan={plan} session={session} />
        <PlanButtons plan={plan} session={session} onDetails={() => setPicked("plan")} />
      </div>
      {session && view === "activity" ? (
        <PlanActivity key={session.id} session={session} />
      ) : (
        <ScrollArea style={{ flex: 1 }} type="auto">
          <div style={{ padding: "12px 14px" }}>
            <PlanDetails plan={plan} />
          </div>
        </ScrollArea>
      )}
      {session && <DiffModal session={session} opened={diffOpen} onClose={() => setDiffOpen(false)} />}
    </section>
  );
}

function PlanActivity({ session }: { session: Session }) {
  const chat = useSessionChat(session.id);
  return (
    <>
      <ServeBanner session={session} />
      <ChatThread session={session} chat={chat} />
    </>
  );
}
