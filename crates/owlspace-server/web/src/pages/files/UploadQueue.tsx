import { useEffect, useRef, useState } from "react";
import { uniqueFilePaths, type PickedFile } from "../../api/file-paths";
import {
  publishFile,
  spaceFileManifest,
  type FileUploadAttempt,
} from "../../api/files";
import { isRevisionConflict } from "../../components/ui/action";
import { sessionProof, type Schema } from "../../api/session";
import {
  spaceDriveAuthorityScope,
  type SpaceDriveTarget,
} from "../../api/space-files-model";
import { Button, Dialog, ErrorState, Pill } from "../../components/ui";
import { useLocale } from "../../i18n/provider";
import { refreshSpaceDrive } from "./model";

const stages = {
  queued: "queued",
  hashing: "hashing",
  uploading: "uploading",
  uploaded: "uploaded",
  skipped: "skipped",
  conflict: "conflict",
  failed: "failed",
} as const;
type Stage = (typeof stages)[keyof typeof stages];
type Item = PickedFile & {
  revision: number;
  existing: boolean;
  key: string;
  attempt: FileUploadAttempt;
  stage: Stage;
  bytes: number;
  error: unknown;
};

export async function runFileQueue<T>(
  items: readonly T[],
  concurrency: number,
  task: (_item: T) => Promise<void>,
) {
  let next = 0;
  await Promise.all(
    Array.from({ length: Math.min(items.length, concurrency) }, async () => {
      while (next < items.length) await task(items[next++]!);
    }),
  );
}

export function UploadQueue({
  drive,
  account,
  picked,
  close,
}: {
  drive: SpaceDriveTarget;
  account: string;
  picked: PickedFile[];
  close: () => void;
}) {
  const { t } = useLocale();
  const [items, setItems] = useState<Item[]>([]);
  const [busy, setBusy] = useState(true);
  const [overwrite, setOverwrite] = useState(false);
  const [attempted, setAttempted] = useState(false);
  const [error, setError] = useState<unknown>();
  const current = useRef<AbortController>(undefined);
  useEffect(() => {
    const controller = new AbortController();
    current.current = controller;
    void (async () => {
      const paths = uniqueFilePaths(picked.map(({ path }) => path));
      const existing = new Map<string, Schema<"SpaceFileDetails">>();
      for (let i = 0; i < paths.length; i += 1000) {
        const { items } = await spaceFileManifest(
          drive,
          paths.slice(i, i + 1000),
          controller.signal,
        );
        for (const item of items) existing.set(item.canonical_path, item);
      }
      if (controller.signal.aborted) return;
      setItems(
        picked.map(({ file }, index) => {
          const path = paths[index]!;
          const prior = existing.get(path);
          return {
            file,
            path,
            revision: prior?.revision ?? 0,
            existing: !!prior?.current_version_id,
            key: crypto.randomUUID(),
            attempt: { operationId: crypto.randomUUID() },
            stage: "queued",
            bytes: 0,
            error: undefined,
          };
        }),
      );
    })()
      .catch((error: unknown) => {
        if (!controller.signal.aborted) setError(error);
      })
      .finally(() => {
        if (current.current === controller) {
          current.current = undefined;
          setBusy(false);
        }
      });
    return () => {
      current.current?.abort();
      current.current = undefined;
    };
  }, [drive, picked]);
  const conflicts = items.filter((item) => item.existing).length;
  const completed = items.filter((item) => item.stage === "uploaded").length;
  const failed = items.filter((item) => item.stage === "failed").length;
  const ready = items.filter(
    (item) => item.stage === "queued" && (!item.existing || overwrite),
  ).length;

  function start(retry: boolean) {
    const controller = new AbortController();
    current.current = controller;
    const proof = sessionProof(account, spaceDriveAuthorityScope(drive));
    const selected = items.filter((item) =>
      retry
        ? item.stage === "failed"
        : item.stage === "queued" && (!item.existing || overwrite),
    );
    const set = (target: Item, update: Partial<Item>) =>
      setItems((previous) =>
        previous.map((item) =>
          item.key === target.key ? { ...item, ...update } : item,
        ),
      );
    setBusy(true);
    setAttempted(true);
    setItems((previous) =>
      previous.map((item) =>
        item.stage === "queued" && item.existing && !overwrite
          ? { ...item, stage: "skipped" }
          : item,
      ),
    );
    const lanes = selected.some(({ file }) => file.size > 32 * 1024 * 1024)
      ? 2
      : 4;
    void runFileQueue(selected, lanes, async (item) => {
      if (controller.signal.aborted) return;
      try {
        proof();
        set(item, { stage: "hashing", bytes: 0, error: undefined });
        await publishFile(
          drive,
          account,
          item.path,
          item.revision,
          item.file,
          item.attempt,
          {
            signal: controller.signal,
            hashProgress: (bytes) => set(item, { bytes }),
            uploading: () =>
              set(item, { stage: "uploading", bytes: item.file.size }),
          },
        );
        set(item, { stage: "uploaded" });
      } catch (error) {
        if (isRevisionConflict(error)) set(item, { stage: "conflict", error });
        else
          set(item, {
            stage: "failed",
            error: controller.signal.aborted ? undefined : error,
          });
      }
    }).finally(() => {
      void refreshSpaceDrive(drive);
      if (current.current === controller) {
        current.current = undefined;
        setBusy(false);
      }
    });
  }

  return (
    <Dialog open title={t("fileQueue.title")} close={close} dismissible={!busy}>
      <div className="stack">
        <ErrorState error={error} />
        <div className="row collab-wrap">
          <Pill>{t("fileQueue.count", { count: picked.length })}</Pill>
          {conflicts > 0 && (
            <Pill tone="warning">
              {t("fileQueue.conflicts", { count: conflicts })}
            </Pill>
          )}
          {attempted && (
            <span className="meta" role="status">
              {t("fileQueue.uploadedCount", { count: completed })}
            </span>
          )}
        </div>
        {!attempted && conflicts > 0 && (
          <label className="row">
            <input
              type="checkbox"
              checked={overwrite}
              onChange={(event) => setOverwrite(event.currentTarget.checked)}
            />
            {t("fileQueue.overwrite")}
          </label>
        )}
        <ul className="file-job-list">
          {items.map((item) => (
            <li key={item.key}>
              <span className="file-job-path">
                <bdi dir="ltr">{item.path}</bdi>
              </span>
              <span className="meta">
                {t(
                  `fileQueue.${item.stage === "queued" && item.existing && !overwrite ? "skipped" : item.stage}`,
                )}
                {item.stage === "hashing" && item.file.size > 0
                  ? ` ${Math.floor((100 * item.bytes) / item.file.size)}%`
                  : ""}
              </span>
              {item.error != null && (
                <ErrorState error={item.error} quotaOrg={drive.org} />
              )}
            </li>
          ))}
        </ul>
        <div className="row collab-wrap">
          {busy ? (
            <Button onClick={() => current.current?.abort()}>
              {t("common.cancel")}
            </Button>
          ) : (
            <>
              <Button onClick={close}>{t("common.close")}</Button>
              {ready > 0 && (
                <Button variant="primary" onClick={() => start(false)}>
                  {t("fileQueue.start", { count: ready })}
                </Button>
              )}
              {failed > 0 && (
                <Button
                  variant={ready ? "secondary" : "primary"}
                  onClick={() => start(true)}
                >
                  {t("fileQueue.retry", { count: failed })}
                </Button>
              )}
            </>
          )}
        </div>
      </div>
    </Dialog>
  );
}
