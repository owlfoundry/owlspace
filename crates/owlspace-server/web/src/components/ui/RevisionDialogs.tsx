import { useLocale } from "../../i18n/provider";
import { type ReactNode, useState } from "react";
import { isRevisionConflict, useAction } from "./action";
import { Button, Dialog, ErrorState } from "./index";

export function EditConflict({
  revision,
  latestRevision,
  acceptLatest,
  refresh,
  children,
}: {
  revision: number;
  latestRevision: number;
  acceptLatest: () => void;
  refresh: () => Promise<unknown>;
  children: ReactNode;
}) {
  const { t } = useLocale();
  const hasLatest = latestRevision > revision;
  return (
    <div className="stack">
      <p role="alert">{t("revision.draftPreserved", { revision })}</p>
      {hasLatest ? (
        <>
          <details open>
            <summary>
              {t("revisionDialogs.reviewSavedRevision")} {latestRevision}
            </summary>
            {children}
          </details>
          <p className="meta">
            {t("revisionDialogs.usingTheLatestRevisionKeepsYourDraft")}
          </p>
          <Button onClick={acceptLatest}>
            {t("revisionDialogs.useLatestRevision")}
          </Button>
        </>
      ) : (
        <Button onClick={() => void refresh()}>
          {t("revisionDialogs.refreshSavedVersion")}
        </Button>
      )}
    </div>
  );
}

export function RevisionDelete({
  revision,
  latestRevision,
  title,
  label,
  close,
  remove,
  refresh,
  children,
}: {
  revision: number;
  latestRevision?: number;
  title: string;
  label: string;
  close: () => void;
  remove: (_expectedRevision: number) => Promise<void>;
  refresh: () => Promise<unknown>;
  children: ReactNode;
}) {
  const { t } = useLocale();
  const [reviewed] = useState({ revision, children });
  const action = useAction();
  const changed =
    (latestRevision ?? revision) !== reviewed.revision ||
    isRevisionConflict(action.error);
  return (
    <Dialog open title={title} close={close} dismissible={!action.pending}>
      {reviewed.children}
      {changed ? (
        <p role="alert">
          {t("revisionDialogs.thisItemChangedCloseThisDialogAnd")}
        </p>
      ) : (
        <ErrorState error={action.error} />
      )}
      <Button
        variant="danger"
        disabled={changed || action.pending}
        onClick={() => {
          if (changed) return;
          void action.run(async () => {
            try {
              await remove(reviewed.revision);
            } catch (error) {
              if (isRevisionConflict(error)) await refresh();
              throw error;
            }
            close();
            await refresh();
          });
        }}
      >
        {label}
      </Button>
    </Dialog>
  );
}
