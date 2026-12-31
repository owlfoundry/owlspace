import { useRef, useState } from "react";
import {
  publishFile,
  spaceFileAtPath,
  type FileUploadAttempt,
} from "../../api/files";
import { ApiError, type Schema } from "../../api/session";
import type { SpaceDriveTarget } from "../../api/space-files-model";
import {
  Button,
  Dialog,
  ErrorState,
  Field,
  FileDropzone,
  Input,
} from "../../components/ui";
import { field, useAction } from "../../components/ui/action";
import { draftLocked } from "../../components/ui/draft-lock";
import { useLocale } from "../../i18n/provider";
import { ValidationError } from "../../i18n/validation-error.ts";
import { refreshSpaceDrive } from "./model";

const isUploadRevisionConflict = (error: unknown) =>
  error instanceof ApiError &&
  error.status === 409 &&
  error.code === "revision_conflict";

export function Upload({
  drive,
  driveName,
  account,
  current,
  close,
}: {
  drive: SpaceDriveTarget;
  driveName: string;
  account: string;
  current?: Schema<"SpaceFilePath">;
  close: () => void;
}) {
  const { t } = useLocale();
  const action = useAction();
  const [lockedDrive] = useState(drive);
  const [lockedDriveName] = useState(driveName);
  const [lockedCurrent] = useState(current);
  const attempt = useRef<
    | { path: string; file: File; revision: number; upload: FileUploadAttempt }
    | undefined
  >(undefined);
  const conflicted = !!lockedCurrent && isUploadRevisionConflict(action.error);
  const locked = draftLocked(action.pending, conflicted);
  const pathLabel =
    lockedDrive.scope === "organization"
      ? t("uploadDialog.organizationRelativePath")
      : lockedDrive.scope === "personal"
        ? t("uploadDialog.personalRelativePath")
        : t("uploadDialog.workspaceRelativePath");
  return (
    <Dialog
      open
      close={close}
      title={
        lockedCurrent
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
          const path =
            lockedCurrent?.canonical_path ?? field(data, "path").trim();
          void action.run(async () => {
            const last = attempt.current;
            const same = last && last.path === path && last.file === file;
            const existing =
              lockedCurrent || same
                ? null
                : await spaceFileAtPath(lockedDrive, path);
            if (existing?.current_version_id)
              throw new ValidationError("validation.existingFile");
            const revision = same
              ? last.revision
              : (lockedCurrent?.revision ?? existing?.revision ?? 0);
            const upload = same
              ? last.upload
              : { operationId: crypto.randomUUID() };
            attempt.current = { path, file, revision, upload };
            try {
              await publishFile(
                lockedDrive,
                account,
                path,
                revision,
                file,
                upload,
              );
            } catch (error) {
              if (error instanceof ApiError && error.status < 500)
                attempt.current = undefined;
              if (isUploadRevisionConflict(error)) {
                await Promise.allSettled([
                  refreshSpaceDrive(lockedDrive),
                  ...(lockedCurrent
                    ? []
                    : [spaceFileAtPath(lockedDrive, path)]),
                ]);
              }
              throw error;
            }
            close();
            await refreshSpaceDrive(lockedDrive);
          });
        }}
      >
        <p className="meta">
          {t("uploadDialog.targetDrive")} <strong>{lockedDriveName}</strong>
        </p>
        <fieldset
          className="operation-fieldset stack"
          disabled={action.pending}
        >
          {lockedCurrent ? (
            <p>
              <code>{lockedCurrent.canonical_path}</code>{" "}
              {t("files.versionRevision", { revision: lockedCurrent.revision })}
            </p>
          ) : (
            <Field label={pathLabel}>
              <Input name="path" required />
            </Field>
          )}
          <Field label={t("common.file")}>
            <FileDropzone
              name="file"
              required
              disabled={action.pending}
              onSelectionChange={() => {
                attempt.current = undefined;
              }}
            />
          </Field>
        </fieldset>
        {conflicted ? (
          <p role="alert">
            {t("uploadDialog.thisFileChangedCloseThisDialogAnd")}
          </p>
        ) : (
          <ErrorState error={action.error} quotaOrg={lockedDrive.org} />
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
