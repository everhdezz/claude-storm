import { createContext, useContext } from "react";
import type { AttachmentRef } from "../../api/sessions";

/** Opens a file in the viewer of the closest `AttachmentViewerProvider`. */
export const OpenAttachment = createContext<(ref: AttachmentRef) => void>(() => undefined);

export function useOpenAttachment(): (ref: AttachmentRef) => void {
  return useContext(OpenAttachment);
}
