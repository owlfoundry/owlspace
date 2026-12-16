import { useState } from "react";
import {
  attachmentConfirmationCurrent,
  attachmentRemoval,
  type AttachmentRemoval,
} from "../api/attachment-model";
import { removeAttachment } from "../api/attachments";
import { useScopeGeneration, type Schema } from "../api/session";
import type { Scope } from "../api/workspace";
import { useLocale } from "../i18n/provider";
import { Button, Dialog, ErrorState } from "./ui";
import { isRevisionConflict, useAction } from "./ui/action";

type Snapshot = AttachmentRemoval & { generation: number; name: string };

export function useAttachmentRemoval(
  scope: Scope,
  file: Schema<"Attachment">,
  refresh: () => Promise<unknown>,
  onRemoved?: () => void,
) {
  const { t } = useLocale();
  const generation = useScopeGeneration(scope);
  const action = useAction();
  const [snapshot, setSnapshot] = useState<Snapshot>();
  const [rejected, setRejected] = useState<Snapshot>();
  const target = attachmentRemoval(file);
  const changed =
    rejected && rejected.generation === generation && rejected.id === file.id;
  const current =
    target && !(changed && rejected.revision === target.revision)
      ? { ...target, generation, name: file.filename }
      : undefined;
  const confirmation =
    current &&
    snapshot?.generation === generation &&
    attachmentConfirmationCurrent(snapshot, file)
      ? snapshot
      : undefined;
  return {
    canRemove: !!current,
    trigger: current && (
      <Button
        variant="quiet-danger"
        disabled={action.pending}
        aria-label={t("common.removeNamed", { name: file.filename })}
        onClick={() => {
          setSnapshot(current);
          setRejected(undefined);
        }}
      >
        {t("common.remove")}
      </Button>
    ),
    dialog: (
      <>
        {changed && <p role="status">{t("files.removeChanged")}</p>}
        {!confirmation && <ErrorState error={action.error} />}
        {confirmation && (
          <Dialog
            open
            title={t("files.removeChat")}
            close={() => setSnapshot(undefined)}
            dismissible={!action.pending}
          >
            <p>{t("files.removeBytes", { name: confirmation.name })}</p>
            <ErrorState error={action.error} />
            <Button
              variant="danger"
              disabled={action.pending}
              onClick={() =>
                void action.run(async () => {
                  try {
                    await removeAttachment(
                      scope,
                      confirmation.id,
                      confirmation.revision,
                    );
                  } catch (error) {
                    if (!isRevisionConflict(error)) throw error;
                    setSnapshot(undefined);
                    setRejected(confirmation);
                    await refresh();
                    return;
                  }
                  setSnapshot(undefined);
                  onRemoved?.();
                  await refresh();
                })
              }
            >
              {t("files.remove")}
            </Button>
          </Dialog>
        )}
      </>
    ),
  };
}
