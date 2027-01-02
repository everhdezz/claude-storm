import { useState } from "react";
import { ActionIcon, Button, Group, Loader, Menu, Text } from "@mantine/core";
import { modals } from "@mantine/modals";
import {
  IconAlertCircle,
  IconAlertTriangle,
  IconArrowBackUp,
  IconCheck,
  IconCircleCheck,
  IconCircleX,
  IconClock,
  IconDots,
  IconEye,
  IconGitMerge,
  IconPlayerPlay,
  IconTestPipe,
  IconTrash,
  IconX,
} from "@tabler/icons-react";
import { planAction } from "../../api/plans";
import { notifyError } from "../../hooks/notify";
import { t } from "../../i18n";
import type { PlanAction, PlanTask, Session } from "../../types";
import { useProjectContext } from "../project/ProjectContext";
import { DiffModal } from "../sessions/DiffModal";
import { planGroup, sharedFiles } from "./groups";
import classes from "./plans.module.css";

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

/** Stopped half way, or finished without proof that it works: only the user moves it on. */
function isStopped(plan: PlanTask): boolean {
  return plan.status === "needsYou" || plan.status === "failed" || plan.status === "review";
}

/** State of a plan at a glance. */
export function PlanIcon({ plan, size = 14 }: { plan: PlanTask; size?: number }) {
  const { sessions } = useProjectContext();
  const style = { flexShrink: 0 };
  switch (planGroup(plan, sessions)) {
    case "needsYou":
      return <IconAlertCircle size={size} style={style} color={`var(--mantine-color-${plan.status === "failed" ? "red" : "yellow"}-4)`} />;
    case "review":
      return <IconEye size={size} style={style} color="var(--mantine-color-yellow-4)" />;
    case "running":
      return <Loader size={size - 2} style={style} />;
    case "queued":
      return <IconClock size={size} style={style} color="var(--mantine-color-dimmed)" />;
    default:
      return plan.status === "cancelled" ? (
        <IconCircleX size={size} style={style} color="var(--mantine-color-dimmed)" />
      ) : (
        <IconCircleCheck size={size} style={style} color="var(--mantine-color-teal-4)" />
      );
  }
}

/** Everything that can be done with a plan. */
export function PlanMenu({ plan, session }: { plan: PlanTask; session: Session | undefined }) {
  const queued = plan.status === "queued";
  const stopped = isStopped(plan);

  function cancel() {
    if (queued) return run(plan, "cancel");
    confirm(t("Cancel the plan"), t("It stops. What it already changed stays where it is."), t("Cancel the plan"), () => run(plan, "cancel"));
  }

  return (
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
  );
}

/** What a plan is waiting for, what it shares with others and why it stopped. */
export function PlanStatus({ plan, session }: { plan: PlanTask; session: Session | undefined }) {
  const { queue } = useProjectContext();
  const stopped = isStopped(plan);
  const shared = plan.status === "queued" ? sharedFiles(plan, queue.plans) : null;
  return (
    <>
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
    </>
  );
}

/** Next steps of a plan that stopped; `onDetails` shows the plan, where its tests are confirmed. */
export function PlanButtons({ plan, session, onDetails }: { plan: PlanTask; session: Session | undefined; onDetails: () => void }) {
  const [diffOpen, setDiffOpen] = useState(false);
  const branch = Boolean(session?.branch);
  const proposed = plan.checks.some((c) => !c.confirmed);
  if (!isStopped(plan) || !session) return null;

  function integrate() {
    confirm(
      t("Merge without tests"),
      t("“{title}” is merged into the project folder without running tests. Look at its changes first.", { title: plan.title }),
      t("Merge"),
      () => run(plan, "integrate"),
    );
  }

  return (
    // Its clicks (and those of the modal inside) must not open the card around it.
    <div onClick={(e) => e.stopPropagation()}>
      <Group gap={6} mt={6}>
        <Button size="compact-xs" variant="light" color="gray" onClick={() => setDiffOpen(true)}>
          {t("View changes")}
        </Button>
        {plan.status === "review" && proposed && (
          <Button size="compact-xs" variant="light" onClick={onDetails}>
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
      <DiffModal session={session} opened={diffOpen} onClose={() => setDiffOpen(false)} />
    </div>
  );
}
