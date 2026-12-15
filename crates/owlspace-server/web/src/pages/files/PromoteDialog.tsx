import { useLocale } from "../../i18n/provider";
import { useState } from "react";
import { attachmentApi } from "../../api/attachments";
import { fileRevision } from "../../api/files";
import { api, required, sessionProof } from "../../api/session";
import { type Scope } from "../../api/workspace";
import { Button, Dialog, ErrorState, Field, Input } from "../../components/ui";
import { useAction } from "../../components/ui/action";
import { type Attachment, refreshFiles } from "./model";

export function Promotion({
  scope,
  file,
  workspace,
  account,
  close,
  privateSource,
  visible = true,
}: {
  scope: Scope;
  file: Attachment;
  workspace: string;
  account: string;
  close: () => void;
  privateSource: boolean;
  visible?: boolean;
}) {
  const { t } = useLocale();
  const action = useAction();
  const [path, setPath] = useState("");
  const [target, setTarget] = useState<{
    path: string;
    expected_revision: number;
    operation_id: string;
    proof: ReturnType<typeof sessionProof>;
  }>();
  if (!visible) return null;
  return (
    <Dialog
      open
      close={close}
      title={t("files.promote")}
      dismissible={!action.pending}
    >
      <form
        className="stack"
        onSubmit={(event) => {
          event.preventDefault();
          void action.run(async () => {
            if (!target) {
              const destination = path.trim();
              if (!destination) return;
              const proof = sessionProof(account, scope);
              const expected_revision = await fileRevision(scope, destination);
              proof();
              setTarget({
                path: destination,
                proof,
                expected_revision,
                operation_id: crypto.randomUUID(),
              });
            } else {
              const { proof, ...body } = target;
              proof();
              required(
                await api.POST(`${attachmentApi}/promote`, {
                  params: { path: { ...scope, id: file.id } },
                  body,
                }),
              );
              close();
              await refreshFiles(scope);
            }
          });
        }}
      >
        <p>
          {t("promoteDialog.destinationWorkspace")} <strong>{workspace}</strong>
        </p>
        {!target ? (
          <Field label={t("promoteDialog.destinationPath")}>
            <Input
              required
              value={path}
              onChange={(event) => setPath(event.target.value)}
            />
          </Field>
        ) : (
          <p>
            {t("promoteDialog.destinationPath2")} <code>{target.path}</code>
            {target.expected_revision > 0 &&
              t("promoteDialog.publishesANewVersion")}
          </p>
        )}
        <aside className="notice">
          {t("files.promoteVisibility", { workspace })}
          {privateSource && t("files.privatePromotion")}
        </aside>
        <ErrorState error={action.error} />
        <div className="row">
          {target && (
            <Button
              disabled={action.pending}
              onClick={() => setTarget(undefined)}
            >
              {t("promoteDialog.editDestination")}
            </Button>
          )}
          <Button type="submit" variant="primary" disabled={action.pending}>
            {target
              ? t("promoteDialog.confirmPromotion")
              : t("promoteDialog.reviewDestination")}
          </Button>
        </div>
      </form>
    </Dialog>
  );
}
