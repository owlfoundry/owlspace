import { draftLocked } from "../../components/ui/draft-lock";
import { useRef } from "react";
import { fileRevision, publishFile } from "../../api/files";
import { type Schema } from "../../api/session";
import { type Scope } from "../../api/workspace";
import {
  Button,
  Dialog,
  ErrorState,
  Field,
  FileDropzone,
  Input,
} from "../../components/ui";
import {
  field,
  isRevisionConflict,
  useAction,
} from "../../components/ui/action";
import { refreshFiles } from "./model";

export function Upload({
  scope,
  account,
  current,
  close,
}: {
  scope: Scope;
  account: string;
  current?: Schema<"SpaceFilePath">;
  close: () => void;
}) {
  const action = useAction();
  const attempt = useRef<
    { path: string; file: File; revision: number; key: string } | undefined
  >(undefined);
  const conflicted = !!current && isRevisionConflict(action.error);
  const locked = draftLocked(action.pending, conflicted);
  return (
    <Dialog
      open
      close={close}
      title={current ? "Upload new version" : "Upload Space File"}
      dismissible={!action.pending}
    >
      <form
        className="stack"
        onSubmit={(event) => {
          event.preventDefault();
          if (locked) return;
          const data = new FormData(event.currentTarget);
          const file = data.get("file");
          if (!(file instanceof File)) return;
          const path = current?.canonical_path ?? field(data, "path").trim();
          void action.run(async () => {
            const last = attempt.current;
            const same =
              last &&
              last.path === path &&
              last.file.name === file.name &&
              last.file.size === file.size &&
              last.file.lastModified === file.lastModified;
            const revision = same
              ? last.revision
              : (current?.revision ?? (await fileRevision(scope, path)));
            if (!current && !same && revision > 0)
              throw new Error(
                "This path already exists. Open it to upload a new version.",
              );
            const key = same ? last.key : crypto.randomUUID();
            attempt.current = { path, file, revision, key };
            try {
              await publishFile(scope, account, path, revision, file, key);
            } catch (error) {
              if (current && isRevisionConflict(error))
                await refreshFiles(scope);
              throw error;
            }
            close();
            await refreshFiles(scope);
          });
        }}
      >
        <fieldset
          className="operation-fieldset stack"
          disabled={action.pending}
        >
          {current ? (
            <p>
              <code>{current.canonical_path}</code> · revision{" "}
              {current.revision}
            </p>
          ) : (
            <Field label="Workspace-relative path">
              <Input name="path" required />
            </Field>
          )}
          <Field label="File">
            <FileDropzone name="file" required disabled={action.pending} />
          </Field>
        </fieldset>
        {conflicted ? (
          <p role="alert">
            This file changed. Close this dialog and reopen it to review the
            current revision before uploading.
          </p>
        ) : (
          <ErrorState error={action.error} />
        )}
        <Button variant="primary" type="submit" disabled={locked}>
          {action.pending ? "Uploading…" : "Publish file"}
        </Button>
      </form>
    </Dialog>
  );
}
