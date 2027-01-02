import { useState } from "react";
import { ActionIcon, Button, Group, Modal, ScrollArea, Text, Tooltip, UnstyledButton } from "@mantine/core";
import { IconChevronDown, IconChevronRight, IconPlayerPause, IconPlayerPlay, IconSettings2 } from "@tabler/icons-react";
import { reorderPlans, setQueuePaused } from "../../api/plans";
import { Island } from "../../components/ide/Island";
import { SortableStrip, useSortableItem } from "../../components/SortableStrip";
import { notifyError } from "../../hooks/notify";
import { t } from "../../i18n";
import type { PlanTask } from "../../types";
import { useProjectContext } from "../project/ProjectContext";
import { GROUPS, groupLabel, planGroup } from "./groups";
import { PlanButtons, PlanIcon, PlanMenu, PlanStatus } from "./PlanActions";
import { PlanDetails } from "./PlanDetails";
import classes from "./plans.module.css";

/** Left tool window with the queue of the whole project: order, pause and limit. Each plan opens inside its chat. */
export function PlansTool({ style, onMinimize }: { style?: React.CSSProperties; onMinimize?: () => void }) {
  const { project, sessions, queue, openSettings, openPlan } = useProjectContext();
  /** A plan shown here because it has no chat left to open it in. */
  const [openId, setOpenId] = useState<string | null>(null);
  const [showFinished, setShowFinished] = useState(false);
  const { plans, paused } = queue;
  const open = plans.find((p) => p.id === openId) ?? null;
  const running = plans.filter((p) => p.status === "running").length;
  const waiting = plans.filter((p) => p.status === "queued");

  function move(from: number, to: number) {
    const ids = waiting.map((p) => p.id);
    ids.splice(to, 0, ...ids.splice(from, 1));
    reorderPlans(project.id, ids).catch((err) => notifyError(err));
  }

  return (
    <Island
      title={
        <>
          {t("Plans")}
          {plans.length > 0 && (
            <Text size="xs" c={paused ? "yellow.4" : "dimmed"} fw={400}>
              {paused ? t("Paused") : t("{running} of {max} running", { running, max: project.maxParallel })}
            </Text>
          )}
        </>
      }
      style={style}
      onMinimize={onMinimize}
      actions={
        <>
          <Tooltip label={t("Limit and worktrees")}>
            <ActionIcon variant="subtle" color="gray" size="sm" onClick={() => openSettings("general")} aria-label={t("Limit and worktrees")}>
              <IconSettings2 size={15} />
            </ActionIcon>
          </Tooltip>
          <Tooltip label={paused ? t("Resume the queue") : t("Pause the queue: running plans continue")}>
            <ActionIcon
              variant={paused ? "light" : "subtle"}
              color={paused ? "yellow" : "gray"}
              size="sm"
              onClick={() => setQueuePaused(project.id, !paused).catch((err) => notifyError(err))}
              aria-label={paused ? t("Resume the queue") : t("Pause the queue")}
            >
              {paused ? <IconPlayerPlay size={15} /> : <IconPlayerPause size={15} />}
            </ActionIcon>
          </Tooltip>
        </>
      }
    >
      <ScrollArea style={{ flex: 1 }} type="auto">
        {plans.length === 0 && (
          <Text size="xs" c="dimmed" ta="center" p="md">
            {t("No plans yet. Ask a chat for changes and, when it proposes its plan, choose “Add to queue”: it runs inside that chat, which stays free.")}
          </Text>
        )}
        {paused && waiting.length > 0 && (
          <Group gap={8} wrap="nowrap" className={classes.paused}>
            <Text size="xs" style={{ flex: 1 }}>
              {t("The queue is paused: nothing new starts.")}
            </Text>
            <Button size="compact-xs" color="yellow" variant="light" onClick={() => setQueuePaused(project.id, false).catch((err) => notifyError(err))}>
              {t("Resume")}
            </Button>
          </Group>
        )}
        {GROUPS.map((group) => {
          const items = plans.filter((p) => planGroup(p, sessions) === group);
          if (items.length === 0) return null;
          const collapsible = group === "finished";
          const cards = items.map((p) => <PlanCard key={p.id} plan={p} onOpen={() => openPlan(p.id) || setOpenId(p.id)} />);
          return (
            <section key={group}>
              <UnstyledButton className={classes.heading} disabled={!collapsible} onClick={() => setShowFinished((v) => !v)}>
                {collapsible && (showFinished ? <IconChevronDown size={12} /> : <IconChevronRight size={12} />)}
                {groupLabel(group)} · {items.length}
              </UnstyledButton>
              {group === "queued" ? (
                <SortableStrip vertical ids={items.map((p) => p.id)} onMove={move}>
                  {cards}
                </SortableStrip>
              ) : (
                (!collapsible || showFinished) && cards
              )}
            </section>
          );
        })}
      </ScrollArea>
      {open && (
        <Modal opened onClose={() => setOpenId(null)} title={open.title} size={820} centered>
          <PlanDetails key={open.id} plan={open} />
        </Modal>
      )}
    </Island>
  );
}

function PlanCard({ plan, onOpen }: { plan: PlanTask; onOpen: () => void }) {
  const { project, sessions } = useProjectContext();
  const item = useSortableItem(plan.id, true);
  const session = sessions.find((s) => s.id === plan.sessionId);
  const origin = sessions.find((s) => s.id === plan.originSessionId);
  const queued = plan.status === "queued";
  const repos = project.repos.filter((r) => plan.repoIds.includes(r.id)).map((r) => r.name);

  return (
    <div
      ref={queued ? item.ref : undefined}
      style={queued ? item.style : undefined}
      {...(queued ? item.attributes : {})}
      {...(queued ? item.listeners : {})}
      className={classes.card}
      data-group={planGroup(plan, sessions)}
      onClick={onOpen}
    >
      <Group justify="space-between" wrap="nowrap" gap={6} align="flex-start">
        <Text size="sm" fw={600} lineClamp={2} style={{ flex: 1 }}>
          {plan.title}
        </Text>
        <div style={{ marginTop: 3 }}>
          <PlanIcon plan={plan} />
        </div>
        <PlanMenu plan={plan} session={session} />
      </Group>
      <Text size="xs" c="dimmed" truncate>
        {[origin?.title, repos.join(", "), plan.status === "cancelled" && t("cancelled")].filter(Boolean).join(" · ")}
      </Text>
      <PlanStatus plan={plan} session={session} />
      <PlanButtons plan={plan} session={session} onDetails={onOpen} />
    </div>
  );
}
