import { t } from "../../i18n";
import type { PlanTask, Session } from "../../types";

/** Sections of the plans tool, in the order they are shown. */
export const GROUPS = ["needsYou", "review", "running", "queued", "finished"] as const;
export type PlanGroup = (typeof GROUPS)[number];

export function groupLabel(group: PlanGroup): string {
  switch (group) {
    case "needsYou":
      return t("Needs you");
    case "review":
      return t("To review");
    case "running":
      return t("Running");
    case "queued":
      return t("In queue");
    default:
      return t("Finished");
  }
}

/** Section of a plan; a running one whose chat is waiting for an answer needs the user. */
export function planGroup(plan: PlanTask, sessions: Session[]): PlanGroup {
  switch (plan.status) {
    case "queued":
    case "review":
    case "needsYou":
      return plan.status;
    case "failed":
      return "needsYou";
    case "running":
      return sessions.some((s) => s.id === plan.sessionId && s.approvals.length > 0) ? "needsYou" : "running";
    default:
      return "finished";
  }
}

/** The first plan ahead of this one (or already running) that changes some of the same files. */
export function sharedFiles(plan: PlanTask, plans: PlanTask[]): PlanTask | null {
  const at = plans.indexOf(plan);
  const same = (other: PlanTask) => other.files.some((f) => plan.files.some((g) => f.repoId === g.repoId && f.path === g.path));
  return plans.find((p, i) => p !== plan && (p.status === "queued" ? i < at : ["running", "needsYou", "review"].includes(p.status)) && same(p)) ?? null;
}
