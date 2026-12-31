import { useEffect, useRef, useState } from "react";
import { listPlans, PLANS_CHANGED } from "../../api/plans";
import { useTauriEvent } from "../../hooks/useTauriEvent";
import type { NotificationMode, PlanQueue } from "../../types";
import { notifyPlan } from "../sessions/sessionNotifications";

/** Statuses in which a plan stopped and only the user can move it on. */
const STOPPED = new Set(["review", "needsYou", "failed"]);

/** Live queue of a project's approved plans; notifies when one stops for the user. */
export function usePlans(projectId: string, notifications: NotificationMode): PlanQueue {
  const [queue, setQueue] = useState<PlanQueue>({ projectId, paused: false, plans: [] });
  const known = useRef<PlanQueue | null>(null);

  useEffect(() => {
    listPlans(projectId)
      .then((loaded) => {
        // An event that arrived meanwhile is newer.
        if (known.current?.projectId === projectId) return;
        known.current = loaded;
        setQueue(loaded);
      })
      .catch(() => undefined);
  }, [projectId]);

  useTauriEvent<PlanQueue>(PLANS_CHANGED, (next) => {
    if (next.projectId !== projectId) return;
    for (const plan of next.plans) {
      const before = known.current?.plans.find((p) => p.id === plan.id);
      if (before?.status === "running" && STOPPED.has(plan.status)) notifyPlan(plan, notifications);
    }
    known.current = next;
    setQueue(next);
  });

  return queue;
}
