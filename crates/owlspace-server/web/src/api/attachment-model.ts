import type { Schema } from "./session";

type Attachment = Schema<"Attachment">;
export type AttachmentRemoval = { id: string; revision: number };

export function attachmentRemoval(
  file: Attachment,
): AttachmentRemoval | undefined {
  if (!file.available || !file.can_delete) return;
  return {
    id: file.id,
    revision:
      file.owner_kind === "channel_message"
        ? file.message_revision
        : file.comment_revision,
  };
}

export function attachmentConfirmationCurrent(
  snapshot: AttachmentRemoval,
  file: Attachment,
) {
  const current = attachmentRemoval(file);
  return current?.id === snapshot.id && current.revision === snapshot.revision;
}
