import { useState } from "react";
import { Text, UnstyledButton } from "@mantine/core";
import { IconChevronDown, IconChevronRight } from "@tabler/icons-react";
import { tn } from "../../i18n";
import type { PlanTask } from "../../types";
import { useProjectContext } from "../project/ProjectContext";
import { GROUPS, isOpenPlan, planGroup, planLabel } from "./groups";
import { PlanIcon } from "./PlanActions";
import classes from "./plans.module.css";

/** The plans of a chat, nested under it in the list of chats. */
export function PlanRows({ plans, openId }: { plans: PlanTask[]; openId: string | null }) {
  const { sessions } = useProjectContext();
  const [showFinished, setShowFinished] = useState(false);
  if (plans.length === 0) return null;
  const order = (p: PlanTask) => GROUPS.indexOf(planGroup(p, sessions));
  const active = plans.filter(isOpenPlan).sort((a, b) => order(a) - order(b));
  const finished = plans.filter((p) => !isOpenPlan(p));
  return (
    <div className={classes.rows}>
      {active.map((p) => (
        <Row key={p.id} plan={p} open={p.id === openId} />
      ))}
      {finished.length > 0 && (
        <UnstyledButton className={classes.row} onClick={() => setShowFinished((v) => !v)} aria-expanded={showFinished}>
          {showFinished ? <IconChevronDown size={12} /> : <IconChevronRight size={12} />}
          <Text size="xs" c="dimmed">
            {tn(finished.length, "{count} finished plan", "{count} finished plans")}
          </Text>
        </UnstyledButton>
      )}
      {showFinished && finished.map((p) => <Row key={p.id} plan={p} open={p.id === openId} />)}
    </div>
  );
}

function Row({ plan, open }: { plan: PlanTask; open: boolean }) {
  const { sessions, openPlan } = useProjectContext();
  return (
    <UnstyledButton className={classes.row} data-open={open || undefined} onClick={() => openPlan(plan.id)} title={`${plan.title} · ${planLabel(plan, sessions)}`}>
      <PlanIcon plan={plan} size={13} />
      <Text size="xs" truncate>
        {plan.title}
      </Text>
    </UnstyledButton>
  );
}
