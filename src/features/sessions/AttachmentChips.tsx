import { CloseButton, Loader, Text, UnstyledButton } from "@mantine/core";
import { IconFile, IconPhoto } from "@tabler/icons-react";
import classes from "./sessions.module.css";
import { t } from "../../i18n";

interface AttachmentChipsProps {
  attachments: string[];
  /** Files still being pasted or uploaded. */
  pasting: number;
  onView: (path: string) => void;
  onRemove: (path: string) => void;
}

/** The files attached to the prompt being written: click one to see it, × to drop it. */
export function AttachmentChips({ attachments, pasting, onView, onRemove }: AttachmentChipsProps) {
  return (
    <>
      {attachments.map((path) => (
        <div key={path} className={classes.attachment} title={path}>
          <UnstyledButton onClick={() => onView(path)} aria-label={t("View attachment")} style={{ display: "flex", alignItems: "center", gap: 4, minWidth: 0 }}>
            {/\.(png|jpe?g|gif|webp|heic|tiff?)$/i.test(path) ? <IconPhoto size={13} /> : <IconFile size={13} />}
            <Text size="xs" truncate maw={180} td="underline" style={{ textUnderlineOffset: 2, textDecorationColor: "var(--mantine-color-dark-3)" }}>
              {path.split(/[\\/]/).pop()}
            </Text>
          </UnstyledButton>
          <CloseButton size="xs" onClick={() => onRemove(path)} aria-label={t("Remove attachment")} />
        </div>
      ))}
      {pasting > 0 && (
        <div className={classes.attachment}>
          <Loader size={10} />
          <Text size="xs">{t("Pasting…")}</Text>
        </div>
      )}
    </>
  );
}
