import { useState } from "react";
import { ActionIcon, Button, Group, Loader, Menu, ScrollArea, Text, Tooltip, UnstyledButton } from "@mantine/core";
import { modals } from "@mantine/modals";
import {
  IconAlertTriangle,
  IconArrowBackUp,
  IconCheck,
  IconChevronDown,
  IconChevronRight,
  IconDots,
  IconFileText,
  IconGitMerge,
  IconMessage,
  IconPlayerPause,
  IconPlayerPlay,
  IconSettings2,
  IconTestPipe,
  IconTrash,
  IconX,
} from "@tabler/icons-react";
import { planAction, reorderPlans, setQueuePaused } from "../../api/plans";
import { Island } from "../../components/ide/Island";
import { SortableStrip, useSortableItem } from "../../components/SortableStrip";
import { notifyError } from "../../hooks/notify";
import { t } from "../../i18n";
import type { PlanAction, PlanTask } from "../../types";
import { useProjectContext } from "../project/ProjectContext";
import { DiffModal } from "../sessions/DiffModal";
import { GROUPS, groupLabel, planGroup, sharedFiles } from "./groups";
import { PlanModal } from "./PlanModal";
import classes from "./plans.module.css";

/** Left tool window with the project's queue of approved plans. */
export function PlansTool({ style, onMinimize }: { style?: React.CSSProperties; onMinimize?: () => void }) {
  const { project, sessions, queue, openSettings } = useProjectContext();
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
            {t("No plans yet. Ask a chat for changes and, when it proposes its plan, choose “Add to queue”: the chat stays free and another one runs it.")}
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
          const cards = items.map((p) => <PlanCard key={p.id} plan={p} onOpen={() => setOpenId(p.id)} />);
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
      {open && <PlanModal key={open.id} plan={open} onClose={() => setOpenId(null)} />}
    </Island>
  );
}

function run(plan: PlanTask, action: PlanAction) {
  planAction(plan.id, action).catch((err) => notifyError(err));
}

function confirm(title: string, text: string, label: string, onConfirm: () => void) {
  modals.openConfirmModal({
    title,
    centered: true,
    children: <Text size="sm">{text}</Text>,
    labels: { confirm: label, cancel: t("Cancel") },
    onConfirm,
  });
}

function PlanCard({ plan, onOpen }: { plan: PlanTask; onOpen: () => void }) {
  const { project, sessions, queue, openChat } = useProjectContext();
  const [diffOpen, setDiffOpen] = useState(false);
  const item = useSortableItem(plan.id, true);
  const session = sessions.find((s) => s.id === plan.sessionId);
  const group = planGroup(plan, sessions);
  const queued = plan.status === "queued";
  const stopped = plan.status === "needsYou" || plan.status === "failed" || plan.status === "review";
  const branch = Boolean(session?.branch);
  const shared = queued ? sharedFiles(plan, queue.plans) : null;
  const repos = project.repos.filter((r) => plan.repoIds.includes(r.id)).map((r) => r.name);
  const proposed = plan.checks.some((c) => !c.confirmed);

  function integrate() {
    confirm(
      t("Merge without tests"),
      t("“{title}” is merged into the project folder without running tests. Look at its changes first.", { title: plan.title }),
      t("Merge"),
      () => run(plan, "integrate"),
    );
  }

  function cancel() {
    if (queued) return run(plan, "cancel");
    confirm(t("Cancel the plan"), t("Its chat stops. What it already changed stays where it is."), t("Cancel the plan"), () => run(plan, "cancel"));
  }

  return (
    <div
      ref={queued ? item.ref : undefined}
      style={queued ? item.style : undefined}
      {...(queued ? item.attributes : {})}
      {...(queued ? item.listeners : {})}
      className={classes.card}
      data-group={group}
      onClick={() => (session ? openChat(session.id) : onOpen())}
    >
      <Group justify="space-between" wrap="nowrap" gap={6} align="flex-start">
        <Text size="sm" fw={600} lineClamp={2} style={{ flex: 1 }}>
          {plan.title}
        </Text>
        {group === "running" && <Loader size={12} mt={4} />}
        <Menu position="bottom-end" withinPortal>
          <Menu.Target>
            <ActionIcon
              variant="subtle"
              color="gray"
              size="sm"
              onClick={(e) => e.stopPropagation()}
              onPointerDown={(e) => e.stopPropagation()}
              aria-label={t("Plan actions")}
            >
              <IconDots size={14} />
            </ActionIcon>
          </Menu.Target>
          <Menu.Dropdown onClick={(e) => e.stopPropagation()} onPointerDown={(e) => e.stopPropagation()}>
            <Menu.Item leftSection={<IconFileText size={13} />} onClick={onOpen}>
              {queued ? t("View and edit") : t("View the plan")}
            </Menu.Item>
            <Menu.Item leftSection={<IconMessage size={13} />} onClick={() => openChat(plan.originSessionId)} disabled={!sessions.some((s) => s.id === plan.originSessionId)}>
              {t("Chat that planned it")}
            </Menu.Item>
            {queued && (
              <Menu.Item leftSection={<IconPlayerPlay size={13} />} onClick={() => run(plan, "start")}>
                {t("Run now")}
              </Menu.Item>
            )}
            {(stopped || plan.status === "cancelled") && (
              <Menu.Item leftSection={<IconArrowBackUp size={13} />} onClick={() => run(plan, "retry")}>
                {session ? t("Continue it") : t("Queue it again")}
              </Menu.Item>
            )}
            {stopped && plan.status !== "failed" && session && (
              <Menu.Item leftSection={<IconTestPipe size={13} />} onClick={() => run(plan, "verify")}>
                {t("Run the tests")}
              </Menu.Item>
            )}
            {stopped && (
              <Menu.Item leftSection={<IconCheck size={13} />} onClick={() => run(plan, "done")}>
                {t("Mark as finished")}
              </Menu.Item>
            )}
            <Menu.Divider />
            {(queued || plan.status === "running" || stopped) && (
              <Menu.Item leftSection={<IconX size={13} />} color="red" onClick={cancel}>
                {t("Cancel the plan")}
              </Menu.Item>
            )}
            {plan.status !== "running" && (
              <Menu.Item leftSection={<IconTrash size={13} />} color="red" onClick={() => run(plan, "remove")}>
                {t("Remove from the list")}
              </Menu.Item>
            )}
          </Menu.Dropdown>
        </Menu>
      </Group>

      <Text size="xs" c="dimmed" truncate>
        {repos.join(", ")}
        {plan.place && ` · ${plan.place === "worktree" ? "worktree" : t("project folder")}`}
        {plan.status === "cancelled" && ` · ${t("cancelled")}`}
      </Text>
      {plan.phase && !plan.waiting && (
        <Text size="xs" c="indigo.3">
          {plan.phase === "checking" ? t("Testing the result…") : t("Merging…")}
        </Text>
      )}
      {plan.waiting && (
        <Text size="xs" c="dimmed" lineClamp={2}>
          {plan.waiting}
        </Text>
      )}
      {shared && (
        <Group gap={4} wrap="nowrap">
          <IconAlertTriangle size={12} color="var(--mantine-color-yellow-5)" style={{ flexShrink: 0 }} />
          <Text size="xs" c="yellow.4" truncate>
            {t("Shares files with “{title}”", { title: shared.title })}
          </Text>
        </Group>
      )}
      {session && session.approvals.length > 0 && (
        <Text size="xs" c="yellow.4">
          {t("needs your answer")}
        </Text>
      )}
      {stopped && plan.note && (
        <Text size="xs" c={plan.status === "failed" ? "red.4" : "yellow.4"} lineClamp={3} className={classes.note}>
          {plan.note}
        </Text>
      )}
      {stopped && session && (
        <Group gap={6} mt={6} onClick={(e) => e.stopPropagation()}>
          <Button size="compact-xs" variant="light" color="gray" onClick={() => setDiffOpen(true)}>
            {t("View changes")}
          </Button>
          {plan.status === "review" && proposed && (
            <Button size="compact-xs" variant="light" onClick={onOpen}>
              {t("Confirm tests")}
            </Button>
          )}
          {branch && plan.status !== "failed" ? (
            <Button size="compact-xs" variant="light" color="teal" leftSection={<IconGitMerge size={12} />} onClick={integrate}>
              {t("Merge")}
            </Button>
          ) : (
            plan.status === "review" && (
              <Button size="compact-xs" variant="light" color="teal" onClick={() => run(plan, "done")}>
                {t("Looks good")}
              </Button>
            )
          )}
          {plan.status !== "review" && (
            <Button size="compact-xs" variant="light" onClick={() => run(plan, "retry")}>
              {t("Continue it")}
            </Button>
          )}
        </Group>
      )}
      {session && (
        // The modal lives inside the card: its clicks must not open the chat.
        <div onClick={(e) => e.stopPropagation()}>
          <DiffModal session={session} opened={diffOpen} onClose={() => setDiffOpen(false)} />
        </div>
      )}
    </div>
  );
}
