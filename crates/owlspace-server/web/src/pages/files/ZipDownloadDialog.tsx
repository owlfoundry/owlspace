import { useEffect, useRef, useState } from "react";
import { downloadZip, selectZipTarget } from "../../api/file-zip";
import { listFolderFiles, spaceFileManifest } from "../../api/files";
import { formatBytes } from "../../api/format";
import { sessionProof, type Schema } from "../../api/session";
import {
  spaceDriveAuthorityScope,
  type SpaceDriveTarget,
} from "../../api/space-files-model";
import { Button, Dialog, ErrorState, Pill } from "../../components/ui";
import { useLocale } from "../../i18n/provider";
import { ValidationError } from "../../i18n/validation-error.ts";

export type ZipSelection =
  { folder: string } | { files: Schema<"SpaceFilePath">[] };

export function ZipDownloadDialog({
  drive,
  account,
  selection,
  close,
}: {
  drive: SpaceDriveTarget;
  account: string;
  selection: ZipSelection;
  close: () => void;
}) {
  const { t, locale } = useLocale();
  const [pending, setPending] = useState(false);
  const [progress, setProgress] = useState({
    completed: 0,
    bytes: 0,
    total: 0,
    size: 0,
  });
  const [done, setDone] = useState(false);
  const [error, setError] = useState<unknown>();
  const current = useRef<AbortController>(undefined);
  useEffect(() => () => current.current?.abort(), []);
  const filename =
    "folder" in selection
      ? `${selection.folder.split("/").at(-1)}.zip`
      : "space-files.zip";

  async function save() {
    const controller = new AbortController();
    current.current = controller;
    const proof = sessionProof(account, spaceDriveAuthorityScope(drive));
    setPending(true);
    setError(undefined);
    try {
      // Acquire the save handle directly from the click, before asynchronous authorization or listing.
      const handle = await selectZipTarget(filename);
      proof();
      const selected =
        "folder" in selection
          ? await listFolderFiles(
              drive,
              selection.folder,
              1000,
              controller.signal,
            )
          : selection.files;
      if (!selected?.length || selected.length > 1000)
        throw new ValidationError("validation.zipLimit");
      const details = await spaceFileManifest(
        drive,
        selected.map((file) => file.canonical_path),
        controller.signal,
      );
      const before = new Map(
        selected.map((file) => [file.path_id, file.current_version_id]),
      );
      if (details.items.length !== selected.length)
        throw new ValidationError("validation.zipStream");
      const files = details.items.map((entry) => {
        const version = entry.current_version;
        if (!version || version.version_id !== before.get(entry.path_id))
          throw new ValidationError("validation.zipStream");
        return {
          name: entry.canonical_path,
          path_id: entry.path_id,
          version_id: version.version_id,
          bytes: version.size_bytes,
          sha256: version.sha256,
        };
      });
      const size = files.reduce((sum, file) => sum + file.bytes, 0);
      setProgress({ completed: 0, bytes: 0, total: files.length, size });
      proof();
      await downloadZip(
        drive,
        files,
        filename,
        handle,
        controller.signal,
        (completed, bytes) => {
          try {
            proof();
          } catch {
            controller.abort();
          }
          setProgress({ completed, bytes, total: files.length, size });
        },
      );
      setDone(true);
    } catch (error) {
      if (
        !(error instanceof DOMException && error.name === "AbortError") &&
        !controller.signal.aborted
      )
        setError(error);
    } finally {
      current.current = undefined;
      setPending(false);
    }
  }
  return (
    <Dialog
      open
      title={t("fileZip.title")}
      close={close}
      dismissible={!pending}
    >
      <div className="stack">
        <p>
          <bdi dir="ltr">{filename}</bdi>
        </p>
        <ErrorState error={error} />
        {done && <Pill>{t("fileZip.done")}</Pill>}
        {(pending || done) && (
          <div className="stack" role="status">
            <progress
              max={progress.size || progress.total || 1}
              value={progress.size ? progress.bytes : progress.completed}
              aria-label={t("fileZip.title")}
            />
            <span className="meta">
              {progress.total
                ? t("fileZip.progress", {
                    completed: progress.completed,
                    total: progress.total,
                    bytes: formatBytes(progress.bytes, locale),
                  })
                : t("fileZip.preparing")}
            </span>
          </div>
        )}
        <div className="row collab-wrap">
          <Button onClick={pending ? () => current.current?.abort() : close}>
            {t(pending ? "common.cancel" : "common.close")}
          </Button>
          {!pending && !done && (
            <Button variant="primary" onClick={() => void save()}>
              {t("fileZip.save")}
            </Button>
          )}
        </div>
      </div>
    </Dialog>
  );
}
