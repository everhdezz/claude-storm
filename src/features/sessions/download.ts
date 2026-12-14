import { notifications } from "@mantine/notifications";
import { save } from "@tauri-apps/plugin-dialog";
import { downloadDir, join } from "@tauri-apps/api/path";
import { attachmentBytes, saveDownload, type AttachmentRef } from "../../api/sessions";
import { errorMessage } from "../../api/tauri";
import { t } from "../../i18n";

/**
 * Saves a copy of an attachment on this machine: asks where (Downloads by default), reads it (from
 * the server when the project is remote) and writes it here.
 */
export async function downloadAttachment(ref: AttachmentRef, name: string): Promise<void> {
  let defaultPath = name;
  try {
    defaultPath = await join(await downloadDir(), name);
  } catch {
    /* the dialog's own default folder */
  }
  const target = await save({ defaultPath, title: t("Download") });
  if (!target) return;
  const id = notifications.show({ loading: true, message: t("Downloading {name}…", { name }), autoClose: false, withCloseButton: false });
  try {
    await saveDownload(target, await attachmentBytes(ref, true));
    notifications.update({ id, loading: false, color: "teal", message: t("Saved to {path}", { path: target }), autoClose: 4000, withCloseButton: true });
  } catch (err) {
    notifications.update({
      id,
      loading: false,
      color: "red",
      title: t("Could not download {name}", { name }),
      message: errorMessage(err),
      autoClose: 7000,
      withCloseButton: true,
    });
  }
}
