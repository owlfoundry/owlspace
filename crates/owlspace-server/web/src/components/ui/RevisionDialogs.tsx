import { type ReactNode, useState } from "react";
import { isRevisionConflict, useAction } from "./action";
import { Button, Dialog, ErrorState } from "./Primitives";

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
  const hasLatest = latestRevision > revision;
  return (
    <div className="stack">
      <p role="alert">
        This item changed since revision {revision}. Your draft is still here.
      </p>
      {hasLatest ? (
        <>
          <details open>
            <summary>Review saved revision {latestRevision}</summary>
            {children}
          </details>
          <p className="meta">
            Using the latest revision keeps your draft. Review it before saving
            over the current settings.
          </p>
          <Button onClick={acceptLatest}>Use latest revision</Button>
        </>
      ) : (
        <Button onClick={() => void refresh()}>Refresh saved version</Button>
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
          This item changed. Close this dialog and reopen it to review the
          current revision before deleting.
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
