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
}: {
  scope: Scope;
  file: Attachment;
  workspace: string;
  account: string;
  close: () => void;
  privateSource: boolean;
}) {
  const action = useAction();
  const [path, setPath] = useState("");
  const [target, setTarget] = useState<{
    path: string;
    expected_revision: number;
    operation_id: string;
  }>();
  return (
    <Dialog
      open
      close={close}
      title="Promote to Space Files"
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
              setTarget({
                path: destination,
                expected_revision: await fileRevision(scope, destination),
                operation_id: crypto.randomUUID(),
              });
            } else {
              sessionProof(account)();
              required(
                await api.POST(`${attachmentApi}/promote`, {
                  params: { path: { ...scope, id: file.id } },
                  body: target,
                }),
              );
              close();
              await refreshFiles(scope);
            }
          });
        }}
      >
        <p>
          Destination Workspace: <strong>{workspace}</strong>
        </p>
        {!target ? (
          <Field label="Destination path">
            <Input
              required
              value={path}
              onChange={(event) => setPath(event.target.value)}
            />
          </Field>
        ) : (
          <p>
            Destination path: <code>{target.path}</code>
            {target.expected_revision > 0 && " · Publishes a new version"}
          </p>
        )}
        <aside className="notice">
          A Space File is visible to anyone with file access in {workspace}.{" "}
          {privateSource &&
            "This can include people who cannot read the private discussion or DM."}
        </aside>
        <ErrorState error={action.error} />
        <div className="row">
          {target && (
            <Button
              disabled={action.pending}
              onClick={() => setTarget(undefined)}
            >
              Edit destination
            </Button>
          )}
          <Button type="submit" variant="primary" disabled={action.pending}>
            {target ? "Confirm promotion" : "Review destination"}
          </Button>
        </div>
      </form>
    </Dialog>
  );
}
