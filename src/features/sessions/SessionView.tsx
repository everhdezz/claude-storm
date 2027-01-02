import { useEffect, useLayoutEffect, useState } from "react";
import { ActionIcon, Badge, Center, Group, Loader, Menu, SegmentedControl, Text, Tooltip } from "@mantine/core";
import { modals } from "@mantine/modals";
import { IconDots, IconEye, IconFileDiff, IconGitBranch, IconGitCommit, IconGitMerge, IconTrash } from "@tabler/icons-react";
import { useNavigate, useParams } from "react-router";
import {
  hasWorktree,
  isBusy,
  updateSession,
  sessionModelLabel,
  sendSessionPrompt,
  sessionCommit,
  sessionMerge,
  sessionRemoveWorktrees,
  stopSession,
} from "../../api/sessions";
import { sendToPlan, updatePlan } from "../../api/plans";
import { Splitter } from "../../components/ide/Splitter";
import { notifyError, notifySuccess } from "../../hooks/notify";
import type { Session } from "../../types";
import { useProjectContext } from "../project/ProjectContext";
import { plansOf } from "../plans/groups";
import { PlanPane } from "../plans/PlanPane";
import { PlanStrip } from "../plans/PlanStrip";
import { ChatThread } from "./ChatThread";
import { Composer } from "./Composer";
import { DiffModal } from "./DiffModal";
import { SessionStatusBadge } from "./SessionStatusBadge";
import { useSessionChat } from "./useSessionChat";
import { WorktreeActions } from "./WorktreeActions";
import { CapabilitySummary } from "./CapabilitySummary";
import { ServeBanner } from "./ServeBanner";
import { PendingQueue } from "./PendingQueue";
import { AllowedToolsBar } from "./ApprovalPrompts";
import classes from "./sessions.module.css";
import planClasses from "../plans/plans.module.css";
import projectClasses from "../project/project.module.css";
import { t } from "../../i18n";

/** Narrower than this, an open plan covers the conversation instead of sitting beside it. */
const SPLIT_MIN = 760;
/** Least width of the conversation and of the plan beside it. */
const COLUMN_MIN = 320;

/** Center island for a selected session: conversation, its plans, branch actions and composer. */
export function SessionView() {
  const { sessionId = "" } = useParams();
  const { project, sessions, settings, account, refreshGit, queue, openPlans, planWidth, resizePlan } = useProjectContext();
  const navigate = useNavigate();
  const session = sessions.find((s) => s.id === sessionId);
  const chat = useSessionChat(sessionId);
  const [diffOpen, setDiffOpen] = useState(false);
  const [injected, setInjected] = useState<{ to: string; text: string; seq: number } | null>(null);
  const [splitRef, splitWidth] = useWidth();

  const plans = plansOf(sessionId, queue.plans);
  const plan = plans.find((p) => p.id === openPlans[sessionId]) ?? null;
  // Opening a plan points the text box at it; the user can point it back at the chat.
  const [toChat, setToChat] = useState(false);
  useEffect(() => setToChat(false), [sessionId, plan?.id]);

  if (!session) {
    return (
      <Center style={{ flex: 1 }}>
        {sessions.length === 0 ? <Loader size="sm" /> : <Text c="dimmed">{t("This session does not exist.")}</Text>}
      </Center>
    );
  }

  const repoNames = session.repoIds.map((id) => project.repos.find((r) => r.id === id)?.name).filter(Boolean);
  const isolated = hasWorktree(session);
  const awaitingWorktree = session.mode === "isolated" && !isolated;
  const consult = session.mode === "consult";
  // Chats from before accounts were per chat have none until their first message: the project's then.
  const chatAccount = session.accountId ? (settings.accounts.find((a) => a.id === session.accountId) ?? null) : account;

  const recipient = plan && !toChat && plan.status !== "cancelled" ? plan : null;
  const runner = recipient ? sessions.find((s) => s.id === recipient.sessionId) : undefined;
  /** Chat the text box writes to; none for a plan still in the queue. */
  const target = recipient ? runner : session;
  const composerKey = recipient ? `plan:${recipient.id}` : session.id;
  const narrow = splitWidth > 0 && splitWidth < SPLIT_MIN;
  const paneMax = Math.max(COLUMN_MIN, splitWidth - COLUMN_MIN);
  const paneWidth = Math.min(paneMax, Math.max(COLUMN_MIN, planWidth ?? Math.round(splitWidth * 0.45)));

  async function sendToRecipient(planId: string, prompt: string, attachments: string[]) {
    try {
      await sendToPlan(planId, prompt, attachments);
      return true;
    } catch (err) {
      notifyError(err, t("Could not send"));
      return false;
    }
  }

  async function send(prompt: string, model: string | null, attachments: string[]) {
    const conflicts = isBusy(session!) ? [] : conflictingSessions(session!, sessions);
    if (conflicts.length > 0) {
      const ok = await confirm(
        t("Another direct session is working on the same repos"),
        t("{sessions} is editing those repos right now. Changes may overwrite each other.", { sessions: conflicts.map((s) => `«${s.title}»`).join(", ") }),
        t("Send anyway"),
      );
      if (!ok) return false;
    }
    try {
      await sendSessionPrompt(session!.id, prompt, model, attachments);
      return true;
    } catch (err) {
      notifyError(err, t("Could not send"));
      return false;
    }
  }

  async function commit() {
    try {
      const done = await sessionCommit(session!.id, session!.title);
      notifySuccess(done.length ? t("Committed in {repos}", { repos: done.join(", ") }) : t("There were no changes to commit"));
    } catch (err) {
      notifyError(err, t("Could not commit"));
    }
  }

  function merge() {
    modals.openConfirmModal({
      title: t("Merge into the base branch"),
      centered: true,
      children: (
        <Text size="sm">
          {t("Runs {command} in each repo, on its base branch ({bases}). The main checkout must be on that branch.", {
            command: `git merge --no-ff ${session!.branch}`,
            bases: Object.values(session!.baseBranches).join(", "),
          })}
        </Text>
      ),
      labels: { confirm: t("Merge"), cancel: t("Cancel") },
      onConfirm: async () => {
        try {
          const merged = await sessionMerge(session!.id);
          notifySuccess(t("Merged: {repos}", { repos: merged.join(" · ") }));
          refreshGit();
        } catch (err) {
          notifyError(err, t("Could not merge"));
        }
      },
    });
  }

  function removeWorktrees(deleteBranch: boolean) {
    modals.openConfirmModal({
      title: deleteBranch ? t("Delete worktree and branch") : t("Delete worktree"),
      centered: true,
      children: (
        <Text size="sm">
          {deleteBranch
            ? t("The working folders and the branch {branch} are deleted. Unmerged changes are lost.", { branch: session!.branch ?? "" })
            : t("The working folders are deleted; the branch {branch} is kept.", { branch: session!.branch ?? "" })}{" "}
          {t("The session will be archived.")}
        </Text>
      ),
      labels: { confirm: t("Delete"), cancel: t("Cancel") },
      confirmProps: { color: "red" },
      onConfirm: () =>
        sessionRemoveWorktrees(session!.id, deleteBranch)
          .then(() => navigate(`/project/${project.id}`))
          .catch((err) => notifyError(err)),
    });
  }

  return (
    <>
      <div className={projectClasses.pageHeader}>
        <div style={{ minWidth: 0 }}>
          <Group gap="xs" wrap="nowrap">
            <Text fw={600} truncate>
              {session.title}
            </Text>
            <SessionStatusBadge session={session} />
          </Group>
          <Group gap={6} mt={2} wrap="nowrap">
            <Tooltip label={t("Model")}>
              <Badge size="xs" variant="default">
                {sessionModelLabel(session, chatAccount, settings)}
              </Badge>
            </Tooltip>
            {repoNames.map((n) => (
              <Badge key={n} size="xs" variant="light" color="gray">
                {n}
              </Badge>
            ))}
            <CapabilitySummary items={chat.items} />
            {isolated && (
              <Group gap={4} wrap="nowrap">
                <IconGitBranch size={12} />
                <Text size="xs" ff="monospace" c="dimmed" truncate>
                  {session.branch}
                </Text>
              </Group>
            )}
            {consult && (
              <Tooltip
                multiline
                w={320}
                label={t("Consult mode: Claude only reads and answers. When you ask for changes it proposes them, and before editing it checks for other work in these repos; if there is any, it asks whether to create a worktree or work in the same folder and branch.")}
              >
                <Group gap={4} wrap="nowrap">
                  <IconEye size={12} />
                  <Text size="xs" c="dimmed" truncate>
                    {t("consult mode")}
                  </Text>
                </Group>
              </Tooltip>
            )}
            {awaitingWorktree && (
              <Tooltip label={t("Isolated session: its worktree and branch are created when Claude starts working. While it only plans, it reads the main checkout.")}>
                <Group gap={4} wrap="nowrap">
                  <IconGitBranch size={12} />
                  <Text size="xs" c="dimmed" truncate>
                    {t("worktree on first edit")}
                  </Text>
                </Group>
              </Tooltip>
            )}
          </Group>
        </div>
        <Group gap={4} wrap="nowrap">
          <Tooltip label={isolated ? t("Diff against the base branch") : t("Uncommitted changes")}>
            <ActionIcon variant="subtle" color="gray" onClick={() => setDiffOpen(true)} aria-label={t("View diff")}>
              <IconFileDiff size={17} />
            </ActionIcon>
          </Tooltip>
          {isolated && (
            <>
              <WorktreeActions session={session} />
              <Tooltip label={t("Commit on the session branch")}>
                <ActionIcon variant="subtle" color="gray" onClick={commit} disabled={isBusy(session)} aria-label="Commit">
                  <IconGitCommit size={17} />
                </ActionIcon>
              </Tooltip>
              <Tooltip label={t("Merge into the base branch")}>
                <ActionIcon variant="subtle" color="gray" onClick={merge} disabled={isBusy(session)} aria-label="Merge">
                  <IconGitMerge size={17} />
                </ActionIcon>
              </Tooltip>
              <Menu position="bottom-end" withinPortal>
                <Menu.Target>
                  <ActionIcon variant="subtle" color="gray" aria-label={t("More")}>
                    <IconDots size={17} />
                  </ActionIcon>
                </Menu.Target>
                <Menu.Dropdown>
                  <Menu.Item leftSection={<IconTrash size={14} />} onClick={() => removeWorktrees(false)}>
                    {t("Delete worktree (keep branch)")}
                  </Menu.Item>
                  <Menu.Item color="red" leftSection={<IconTrash size={14} />} onClick={() => removeWorktrees(true)}>
                    {t("Delete worktree and branch")}
                  </Menu.Item>
                </Menu.Dropdown>
              </Menu>
            </>
          )}
        </Group>
      </div>
      <ServeBanner session={session} />
      <PlanStrip plans={plans} openId={plan?.id ?? null} />
      <div ref={splitRef} className={planClasses.split}>
        <div className={planClasses.splitMain}>
          <ChatThread session={session} chat={chat} />
        </div>
        {plan && !narrow && <Splitter direction="horizontal" value={paneWidth} min={COLUMN_MIN} max={paneMax} invert onChange={resizePlan} />}
        {plan && <PlanPane key={plan.id} plan={plan} narrow={narrow} width={paneWidth} />}
      </div>
      <div className={classes.composerWrap} data-to-plan={recipient ? true : undefined}>
        {plan && (
          <Group gap={8} mb={6} wrap="nowrap">
            <Text size="xs" c="dimmed">
              {t("To:")}
            </Text>
            <SegmentedControl
              size="xs"
              color={recipient ? "teal" : undefined}
              value={recipient ? "plan" : "chat"}
              onChange={(v) => setToChat(v === "chat")}
              data={[
                { value: "plan", label: <span className={classes.recipient}>{t("Plan: {title}", { title: plan.title })}</span>, disabled: plan.status === "cancelled" },
                { value: "chat", label: t("This chat") },
              ]}
            />
            {plan.status === "cancelled" && (
              <Text size="xs" c="dimmed" truncate>
                {t("A cancelled plan gets no messages; continue it first.")}
              </Text>
            )}
          </Group>
        )}
        {target && <AllowedToolsBar session={target} />}
        {target && <PendingQueue session={target} onEdit={(text) => setInjected((prev) => ({ to: composerKey, text, seq: (prev?.seq ?? 0) + 1 }))} />}
        {recipient ? (
          <Composer
            key={composerKey}
            draftKey={`${project.id}:${composerKey}`}
            lockedAccount={chatAccount}
            injected={injected?.to === composerKey ? injected : null}
            placeholder={
              recipient.status === "queued"
                ? t("Add something to this plan before it starts…")
                : runner && isBusy(runner)
                  ? t("Tell this plan something; it gets it when Claude finishes its turn…")
                  : t("Ask this plan for something…")
            }
            model={runner ? runner.model : recipient.model}
            onModelChange={(model) => (runner ? updateSession(runner.id, { model: model ?? "" }) : updatePlan(recipient.id, { model: model ?? "" })).catch((err) => notifyError(err))}
            permissionMode={runner ? runner.permissionMode : recipient.permissionMode}
            onPermissionModeChange={(permissionMode) =>
              (runner ? updateSession(runner.id, { permissionMode }) : updatePlan(recipient.id, { permissionMode })).catch((err) => notifyError(err))
            }
            canOnlyPlan={false}
            busy={Boolean(runner && isBusy(runner))}
            autoFocus
            onSend={(prompt, _model, attachments) => sendToRecipient(recipient.id, prompt, attachments)}
            onStop={runner ? () => stopSession(runner.id).catch((err) => notifyError(err)) : undefined}
          />
        ) : (
          <Composer
            key={composerKey}
            draftKey={`${project.id}:${composerKey}`}
            lockedAccount={chatAccount}
            injected={injected?.to === composerKey ? injected : null}
            placeholder={
              isBusy(session) ? t("Write your next message; it is queued and sent when Claude finishes…") : t("Continue the conversation…")
            }
            model={session.model}
            onModelChange={(model) => updateSession(session.id, { model: model ?? "" }).catch((err) => notifyError(err))}
            permissionMode={session.permissionMode}
            onPermissionModeChange={(mode) => updateSession(session.id, { permissionMode: mode }).catch((err) => notifyError(err))}
            busy={isBusy(session)}
            autoFocus
            onSend={send}
            onStop={() => stopSession(session.id).catch((err) => notifyError(err))}
          />
        )}
      </div>
      <DiffModal session={session} opened={diffOpen} onClose={() => setDiffOpen(false)} />
    </>
  );
}

/** Live width of an element that may mount later than its component (the chat waits for its session). */
function useWidth(): [(node: HTMLElement | null) => void, number] {
  const [node, setNode] = useState<HTMLElement | null>(null);
  const [width, setWidth] = useState(0);
  useLayoutEffect(() => {
    if (!node) return;
    setWidth(node.clientWidth);
    const observer = new ResizeObserver(() => setWidth(node.clientWidth));
    observer.observe(node);
    return () => observer.disconnect();
  }, [node]);
  return [setNode, width];
}

/** Other direct sessions working right now on any of the same repos. */
function conflictingSessions(session: Session, all: Session[]): Session[] {
  if (session.mode !== "direct") return [];
  return all.filter(
    (s) => s.id !== session.id && s.mode === "direct" && s.status === "working" && s.repoIds.some((r) => session.repoIds.includes(r)),
  );
}

/** Promise-based confirm modal. */
function confirm(title: string, body: string, confirmLabel: string): Promise<boolean> {
  return new Promise((resolve) => {
    modals.openConfirmModal({
      title,
      centered: true,
      children: <Text size="sm">{body}</Text>,
      labels: { confirm: confirmLabel, cancel: "Cancelar" },
      onConfirm: () => resolve(true),
      onCancel: () => resolve(false),
      onClose: () => resolve(false),
    });
  });
}
