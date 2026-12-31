import { useEffect, useState } from "react";
import { Button, Checkbox, Code, Group, Loader, Modal, ScrollArea, Select, Stack, Text, Textarea, TextInput } from "@mantine/core";
import { planAction, planText, updatePlan, type PlanPatch } from "../../api/plans";
import { PERMISSION_OPTIONS } from "../../api/sessions";
import { modelOptions } from "../../api/settings";
import { notifyError } from "../../hooks/notify";
import { t } from "../../i18n";
import type { PlanContext, PlanPlace, PlanTask } from "../../types";
import { useProjectContext } from "../project/ProjectContext";
import { Markdown } from "../sessions/Markdown";
import classes from "./plans.module.css";

/** A plan in full: its text, where and how it runs, and the tests that decide whether it is merged. */
export function PlanModal({ plan, onClose }: { plan: PlanTask; onClose: () => void }) {
  const { project, settings, queue } = useProjectContext();
  const [text, setText] = useState<string | null>(null);
  const [draft, setDraft] = useState<string | null>(null);
  const editable = plan.status === "queued";
  const repoName = (id: string) => project.repos.find((r) => r.id === id)?.name ?? "?";
  const others = queue.plans.filter((p) => p.id !== plan.id && !["done", "cancelled"].includes(p.status));

  useEffect(() => {
    planText(plan.id)
      .then(setText)
      .catch((err) => notifyError(err));
  }, [plan.id]);

  function patch(change: PlanPatch) {
    return updatePlan(plan.id, change).catch((err) => notifyError(err));
  }

  async function saveText() {
    if (draft === null) return;
    try {
      await updatePlan(plan.id, { text: draft });
      setText(draft);
      setDraft(null);
    } catch (err) {
      notifyError(err);
    }
  }

  async function toggleCheck(index: number, confirmed: boolean) {
    await patch({ checks: plan.checks.map((c, i) => (i === index ? { ...c, confirmed } : c)) });
  }

  return (
    <Modal opened onClose={onClose} title={plan.title} size={820} centered>
      <Stack gap="sm">
        {editable && (
          <>
            <TextInput
              size="xs"
              label={t("Title")}
              defaultValue={plan.title}
              onBlur={(e) => e.currentTarget.value.trim() && e.currentTarget.value !== plan.title && patch({ title: e.currentTarget.value })}
            />
            <Group gap="sm" grow>
              <Select
                size="xs"
                label={t("Where it works")}
                allowDeselect={false}
                value={plan.placeChoice}
                onChange={(v) => v && patch({ placeChoice: v as PlanPlace })}
                data={[
                  { value: "auto", label: t("Automatic") },
                  { value: "main", label: t("Project folder") },
                  { value: "worktree", label: "Worktree" },
                ]}
              />
              <Select
                size="xs"
                label={t("Context")}
                allowDeselect={false}
                value={plan.contextChoice}
                onChange={(v) => v && patch({ contextChoice: v as PlanContext })}
                data={[
                  { value: "auto", label: plan.needsConversation ? t("Automatic: inherits the conversation") : t("Automatic: starts clean") },
                  { value: "clean", label: t("Start clean") },
                  { value: "conversation", label: t("Inherit the conversation") },
                ]}
              />
              <Select
                size="xs"
                label={t("After")}
                placeholder={t("No order")}
                clearable
                value={plan.after}
                onChange={(v) => patch({ after: v ?? "" })}
                data={others.map((p) => ({ value: p.id, label: p.title }))}
              />
            </Group>
            <Group gap="sm" grow>
              <Select
                size="xs"
                label={t("Model")}
                placeholder={t("Default")}
                clearable
                value={plan.model}
                onChange={(v) => patch({ model: v ?? "" })}
                data={modelOptions(settings.catalog)}
              />
              <Select
                size="xs"
                label={t("Permissions")}
                allowDeselect={false}
                value={plan.permissionMode}
                onChange={(v) => v && patch({ permissionMode: v })}
                data={PERMISSION_OPTIONS.filter((o) => o.value !== "plan").map((o) => ({ value: o.value, label: o.label }))}
              />
            </Group>
          </>
        )}
        {plan.place && plan.placeReason && (
          <Text size="xs" c="dimmed">
            {plan.place === "worktree" ? "Worktree" : t("Project folder")}: {plan.placeReason}
          </Text>
        )}
        {plan.note && !editable && (
          <Code block className={classes.output}>
            {plan.note}
          </Code>
        )}
        {plan.checks.length > 0 && (
          <div>
            <Text size="xs" fw={600}>
              {t("Tests Claude proposes")}
            </Text>
            <Text size="xs" c="dimmed" mb={6}>
              {t("They only run if you confirm them. The test commands of each repo always run.")}
            </Text>
            <Stack gap={6}>
              {plan.checks.map((c, i) => (
                <Checkbox
                  key={`${c.repoId}:${c.command}`}
                  size="xs"
                  checked={c.confirmed}
                  onChange={(e) => toggleCheck(i, e.currentTarget.checked)}
                  label={
                    <>
                      <Code>{c.command}</Code> <Text span size="xs" c="dimmed">{repoName(c.repoId)}</Text>
                    </>
                  }
                />
              ))}
            </Stack>
            {plan.status === "review" && plan.checks.some((c) => c.confirmed) && (
              <Button size="compact-xs" mt={8} onClick={() => planAction(plan.id, "verify").then(onClose, (err) => notifyError(err))}>
                {t("Run the tests")}
              </Button>
            )}
          </div>
        )}
        {plan.files.length > 0 && (
          <Text size="xs" c="dimmed" lineClamp={4}>
            {t("Files")}: {plan.files.map((f) => `${repoName(f.repoId)}/${f.path}`).join(", ")}
          </Text>
        )}
        {plan.brief && (
          <div>
            <Text size="xs" fw={600} mb={2}>
              {t("Notes from the chat that planned it")}
            </Text>
            <Markdown text={plan.brief} muted />
          </div>
        )}
        <Group justify="space-between">
          <Text size="xs" fw={600}>
            {t("Plan")}
          </Text>
          {editable && text !== null && draft === null && (
            <Button size="compact-xs" variant="subtle" color="gray" onClick={() => setDraft(text)}>
              {t("Edit")}
            </Button>
          )}
          {draft !== null && (
            <Group gap={6}>
              <Button size="compact-xs" variant="subtle" color="gray" onClick={() => setDraft(null)}>
                {t("Cancel")}
              </Button>
              <Button size="compact-xs" onClick={saveText} disabled={!draft.trim()}>
                {t("Save")}
              </Button>
            </Group>
          )}
        </Group>
        {text === null ? (
          <Loader size="sm" />
        ) : draft !== null ? (
          <Textarea autosize minRows={12} maxRows={24} value={draft} onChange={(e) => setDraft(e.currentTarget.value)} styles={{ input: { fontFamily: "monospace", fontSize: 12 } }} />
        ) : (
          <ScrollArea.Autosize mah="50vh">
            <Markdown text={text} />
          </ScrollArea.Autosize>
        )}
      </Stack>
    </Modal>
  );
}
