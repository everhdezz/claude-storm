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

/** The plans queued from a chat. */
export function plansOf(sessionId: string, plans: PlanTask[]): PlanTask[] {
  return plans.filter((p) => p.originSessionId === sessionId);
}

/**
 * The chat a plan's chat belongs to, inside which it is shown. Null for ordinary chats and for those
 * whose origin is gone (deleted, or archived without them), which are shown on their own.
 */
export function ownerOf(session: Session, sessions: Session[], plans: PlanTask[]): Session | null {
  const plan = session.planId ? plans.find((p) => p.id === session.planId) : undefined;
  const origin = plan && sessions.find((s) => s.id === plan.originSessionId);
  return origin && origin.id !== session.id && (!origin.archived || session.archived) ? origin : null;
}

/** Whether a plan still has to run or be settled by the user. */
export function isOpenPlan(plan: PlanTask): boolean {
  return plan.status !== "done" && plan.status !== "cancelled";
}

/** What a plan is doing, in a couple of words. */
export function planLabel(plan: PlanTask, sessions: Session[]): string {
  if (plan.status === "done") return t("Finished");
  if (plan.status === "cancelled") return t("Cancelled");
  if (plan.phase && !plan.waiting) return plan.phase === "checking" ? t("Testing the result…") : t("Merging…");
  return groupLabel(planGroup(plan, sessions));
}

/** The first plan ahead of this one (or already running) that changes some of the same files. */
export function sharedFiles(plan: PlanTask, plans: PlanTask[]): PlanTask | null {
  const at = plans.indexOf(plan);
  const same = (other: PlanTask) => other.files.some((f) => plan.files.some((g) => f.repoId === g.repoId && f.path === g.path));
  return plans.find((p, i) => p !== plan && (p.status === "queued" ? i < at : ["running", "needsYou", "review"].includes(p.status)) && same(p)) ?? null;
}
