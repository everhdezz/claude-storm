import { Menu, Text, UnstyledButton } from "@mantine/core";
import { IconChevronDown, IconListCheck } from "@tabler/icons-react";
import { t } from "../../i18n";
import type { PlanTask } from "../../types";
import { useProjectContext } from "../project/ProjectContext";
import { GROUPS, groupLabel, planGroup } from "./groups";
import { PlanIcon } from "./PlanActions";
import classes from "./plans.module.css";

/** Plans of a chat, over its conversation: one chip each, with the queued and finished ones grouped. */
export function PlanStrip({ plans, openId }: { plans: PlanTask[]; openId: string | null }) {
  const { sessions, openPlan, closePlan } = useProjectContext();
  if (plans.length === 0) return null;
  return (
    <div className={classes.strip}>
      <IconListCheck size={14} color="var(--mantine-color-dimmed)" style={{ flexShrink: 0 }} aria-label={t("Plans")} />
      {GROUPS.map((group) => {
        const items = plans.filter((p) => planGroup(p, sessions) === group);
        const grouped = (group === "queued" || group === "finished") && items.length > 1;
        // The open one keeps its own chip, so it is always clear which one is on screen.
        const chips = grouped ? items.filter((p) => p.id === openId) : items;
        const rest = items.filter((p) => !chips.includes(p));
        return (
          <div key={group} style={{ display: "contents" }}>
            {chips.map((p) => (
              <UnstyledButton
                key={p.id}
                className={classes.chip}
                data-group={group}
                data-open={p.id === openId || undefined}
                aria-pressed={p.id === openId}
                title={`${p.title} · ${groupLabel(group)}`}
                onClick={() => (p.id === openId ? closePlan(p.originSessionId) : openPlan(p.id))}
              >
                <PlanIcon plan={p} size={13} />
                <Text size="xs" truncate>
                  {p.title}
                </Text>
              </UnstyledButton>
            ))}
            {rest.length > 0 && (
              <Menu position="bottom-start" withinPortal shadow="md">
                <Menu.Target>
                  <UnstyledButton className={classes.chip}>
                    <Text size="xs" c="dimmed">
                      {groupLabel(group)} · {rest.length}
                    </Text>
                    <IconChevronDown size={11} />
                  </UnstyledButton>
                </Menu.Target>
                <Menu.Dropdown mah={320} style={{ overflowY: "auto" }}>
                  {rest.map((p) => (
                    <Menu.Item key={p.id} leftSection={<PlanIcon plan={p} />} onClick={() => openPlan(p.id)}>
                      {p.title}
                    </Menu.Item>
                  ))}
                </Menu.Dropdown>
              </Menu>
            )}
          </div>
        );
      })}
    </div>
  );
}
