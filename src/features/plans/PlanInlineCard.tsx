import { Group, Text, UnstyledButton } from "@mantine/core";
import { IconChevronRight, IconListCheck } from "@tabler/icons-react";
import { t } from "../../i18n";
import { useProjectContext } from "../project/ProjectContext";
import { planGroup, planLabel } from "./groups";
import { PlanIcon } from "./PlanActions";
import classes from "./plans.module.css";

/** A queued plan where it was approved in the conversation, with its state now. */
export function PlanInlineCard({ planId, title }: { planId: string; title: string }) {
  const { queue, sessions, openPlan } = useProjectContext();
  const plan = queue.plans.find((p) => p.id === planId);
  if (!plan) {
    return (
      <div className={classes.inline}>
        <IconListCheck size={16} color="var(--mantine-color-dimmed)" />
        <Text size="sm" c="dimmed" truncate>
          {title} · {t("no longer in the list")}
        </Text>
      </div>
    );
  }
  return (
    <UnstyledButton className={classes.inline} data-group={planGroup(plan, sessions)} onClick={() => openPlan(plan.id)}>
      <PlanIcon plan={plan} size={16} />
      <div style={{ flex: 1, minWidth: 0 }}>
        <Text size="sm" fw={600} truncate>
          {plan.title}
        </Text>
        <Text size="xs" c="dimmed" truncate>
          {[planLabel(plan, sessions), plan.waiting].filter(Boolean).join(" · ")}
        </Text>
      </div>
      <Group gap={2} wrap="nowrap" c="dimmed">
        <Text size="xs">{t("Open")}</Text>
        <IconChevronRight size={14} />
      </Group>
    </UnstyledButton>
  );
}
