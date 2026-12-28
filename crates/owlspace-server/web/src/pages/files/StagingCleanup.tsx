import { createContext, useState, type ReactNode } from "react";
import { deleteStagingFile } from "../../api/files";
import type { PagesScope } from "../../api/pages";
import { sessionProof, type Schema } from "../../api/session";
import { Button, Dialog, ErrorState, FormActions } from "../../components/ui";
import { useAction } from "../../components/ui/action";
import { useLocale } from "../../i18n/provider";
import { refreshSpaceDrive } from "./model";
import { runFileQueue } from "./UploadQueue";

export const RememberStaging = createContext<
  (_files: Iterable<Schema<"SpaceFileVersion">>) => void
>(() => {});

export function StagingCleanup({
  scope,
  children,
}: {
  scope: PagesScope;
  children: ReactNode;
}) {
  const { t } = useLocale();
  const [files, setFiles] = useState<readonly string[]>([]);
  const [open, setOpen] = useState(false);
  const action = useAction();
  function clean() {
    void action.run(async () => {
      const proof = sessionProof(scope.account, {
        org: scope.org,
        workspace: scope.workspace,
      });
      const removed = new Set<string>();
      let failed: unknown;
      await runFileQueue(files, 4, async (pathId) => {
        try {
          proof();
          await deleteStagingFile(scope, pathId, 1);
          removed.add(pathId);
        } catch (error) {
          failed ??= error;
        }
      });
      setFiles((previous) => previous.filter((id) => !removed.has(id)));
      if (removed.size) {
        void refreshSpaceDrive({
          scope: "workspace",
          org: scope.org,
          workspace: scope.workspace,
        });
      }
      if (failed) throw failed;
      setOpen(false);
    });
  }

  return (
    <RememberStaging.Provider
      value={(versions) => {
        const ids = Array.from(versions, ({ path_id }) => path_id);
        if (ids.length)
          setFiles((previous) => Array.from(new Set([...previous, ...ids])));
      }}
    >
      {files.length > 0 && (
        <Button onClick={() => setOpen(true)}>{t("pages.cleanup")}</Button>
      )}
      {children}
      {open && (
        <Dialog
          open
          title={t("pages.cleanup")}
          close={() => setOpen(false)}
          dismissible={!action.pending}
        >
          <div className="stack">
            <p>{t("pages.cleanupConfirm", { count: files.length })}</p>
            <p className="meta">{t("pages.cleanupProtection")}</p>
            <ErrorState error={action.error} />
            <FormActions>
              <Button onClick={() => setOpen(false)} disabled={action.pending}>
                {t("common.cancel")}
              </Button>
              <Button
                variant="danger"
                onClick={clean}
                disabled={action.pending}
              >
                {t("pages.cleanupDelete")}
              </Button>
            </FormActions>
          </div>
        </Dialog>
      )}
    </RememberStaging.Provider>
  );
}
