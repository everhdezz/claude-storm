import type { PlanAction, PlanCheck, PlanContext, PlanPlace, PlanQueue, PlanTask, WorktreePolicy } from "../types";
import { call } from "./tauri";

export const PLANS_CHANGED = "plans-changed";

/** The project's queue of approved plans, in order. */
export function listPlans(projectId: string): Promise<PlanQueue> {
  return call("list_plans", { projectId });
}

/** The Markdown of a plan. */
export function planText(planId: string): Promise<string> {
  return call("plan_text", { planId });
}

/** Editable fields of a queued plan; `after` empty means none. */
export interface PlanPatch {
  title?: string;
  text?: string;
  placeChoice?: PlanPlace;
  contextChoice?: PlanContext;
  model?: string;
  permissionMode?: string;
  after?: string;
  checks?: PlanCheck[];
}

export function updatePlan(planId: string, patch: PlanPatch): Promise<PlanTask> {
  return call("update_plan", { planId, patch });
}

export function reorderPlans(projectId: string, planIds: string[]): Promise<void> {
  return call("reorder_plans", { projectId, planIds });
}

export function planAction(planId: string, action: PlanAction): Promise<void> {
  return call("plan_action", { planId, action });
}

/** Tells a plan something: added to its text while it is queued, sent to the Claude that runs it otherwise. */
export function sendToPlan(planId: string, prompt: string, attachments: string[]): Promise<void> {
  return call("send_to_plan", { planId, prompt, attachments });
}

/** Paused queues start nothing new; running plans continue. */
export function setQueuePaused(projectId: string, paused: boolean): Promise<void> {
  return call("set_queue_paused", { projectId, paused });
}

/** How many plans run at once in a project, and whether they may use worktrees. */
export function setProjectQueue(projectId: string, patch: { maxParallel?: number; worktreePolicy?: WorktreePolicy }): Promise<void> {
  return call("set_project_queue", { projectId, maxParallel: patch.maxParallel ?? null, worktreePolicy: patch.worktreePolicy ?? null });
}
