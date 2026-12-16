import { ValidationError } from "../../i18n/validation-error.ts";
import { useLocale } from "../../i18n/provider";
import { draftLocked } from "../../components/ui/draft-lock";
import { useRef } from "react";
import { spaceFileAtPath, publishFile } from "../../api/files";
import { ApiError, type Schema } from "../../api/session";
import { type Scope } from "../../api/workspace";
import {
  Button,
  Dialog,
  ErrorState,
  Field,
  FileDropzone,
  Input,
} from "../../components/ui";
import { field, useAction } from "../../components/ui/action";
import { refreshFiles } from "./model";

const isUploadRevisionConflict = (error: unknown) =>
  error instanceof ApiError &&
  error.status === 409 &&
  error.code === "revision_conflict";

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
  const { t } = useLocale();
  const action = useAction();
  const attempt = useRef<
    { path: string; file: File; revision: number; key: string } | undefined
  >(undefined);
  const conflicted = !!current && isUploadRevisionConflict(action.error);
  const locked = draftLocked(action.pending, conflicted);
  return (
    <Dialog
      open
      close={close}
      title={
        current
          ? t("spaceFilesTab.uploadNewVersion")
          : t("uploadDialog.uploadSpaceFile")
      }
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
            const existing =
              current || same ? null : await spaceFileAtPath(scope, path);
            if (existing?.current_version_id)
              throw new ValidationError("validation.existingFile");
            const revision = same
              ? last.revision
              : (current?.revision ?? existing?.revision ?? 0);
            const key = same ? last.key : crypto.randomUUID();
            attempt.current = { path, file, revision, key };
            try {
              await publishFile(scope, account, path, revision, file, key);
            } catch (error) {
              if (error instanceof ApiError && error.status < 500)
                attempt.current = undefined;
              if (isUploadRevisionConflict(error)) {
                await Promise.allSettled([
                  refreshFiles(scope),
                  ...(current ? [] : [spaceFileAtPath(scope, path)]),
                ]);
              }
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
              <code>{current.canonical_path}</code>{" "}
              {t("files.versionRevision", { revision: current.revision })}
            </p>
          ) : (
            <Field label={t("uploadDialog.workspaceRelativePath")}>
              <Input name="path" required />
            </Field>
          )}
          <Field label={t("common.file")}>
            <FileDropzone name="file" required disabled={action.pending} />
          </Field>
        </fieldset>
        {conflicted ? (
          <p role="alert">
            {t("uploadDialog.thisFileChangedCloseThisDialogAnd")}
          </p>
        ) : (
          <ErrorState error={action.error} />
        )}
        <Button variant="primary" type="submit" disabled={locked}>
          {action.pending
            ? t("uploadDialog.uploading")
            : t("uploadDialog.publishFile")}
        </Button>
      </form>
    </Dialog>
  );
}
