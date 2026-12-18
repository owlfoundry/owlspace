import { formatBytes } from "../../api/format";
import { useLocale } from "../../i18n/provider";
import { useInfiniteQuery, useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { downloadVersion, spaceFilesApi } from "../../api/files";
import { api, required, type Schema } from "../../api/session";
import { readable, workspaceKey, type Scope } from "../../api/workspace";
import {
  Button,
  Dialog,
  Icon,
  EmptyState,
  ErrorState,
  Skeleton,
} from "../../components/ui";
import { useAction } from "../../components/ui/action";
import { RevisionDelete } from "../../components/ui/RevisionDialogs";
import { refreshFiles } from "./model";
import { Upload } from "./UploadDialog";

export function SpaceVersionFacts({
  version,
}: {
  version: Schema<"SpaceFileVersion">;
}) {
  const { locale, t } = useLocale();
  return (
    <dl className="collab-facts">
      <dt>{t("files.versionId")}</dt>
      <dd>
        <code>{version.version_id}</code>
      </dd>
      <dt>{t("common.size")}</dt>
      <dd>{formatBytes(version.size_bytes, locale)}</dd>
      <dt>{t("common.type")}</dt>
      <dd>{version.content_type}</dd>
      <dt>SHA-256</dt>
      <dd>
        <code>{version.sha256}</code>
      </dd>
    </dl>
  );
}

export function SpaceFilesTab({
  scope,
  account,
  writable,
  canDelete,
}: {
  scope: Scope;
  account: string;
  writable: boolean;
  canDelete: boolean;
}) {
  const { t } = useLocale();
  const query = useInfiniteQuery({
    queryKey: workspaceKey(scope, "files", "space"),
    initialPageParam: "",
    queryFn: async ({ pageParam, signal }) =>
      required(
        await api.GET(spaceFilesApi, {
          params: { path: scope, query: pageParam ? { after: pageParam } : {} },
          signal,
        }),
      ),
    getNextPageParam: (page) => page.next_after ?? undefined,
  });
  const files = readable(query)?.pages.flatMap((page) => page.paths);
  return (
    <>
      {query.isPending && <Skeleton label={t("files.loading")} />}
      <ErrorState error={query.error} />
      {files &&
        (files.length ? (
          <ul className="collab-list space-file-list collection-list">
            {files.map((entry) => (
              <SpaceItem
                key={entry.path_id}
                scope={scope}
                entry={entry}
                account={account}
                writable={writable}
                canDelete={canDelete}
              />
            ))}
          </ul>
        ) : (
          <EmptyState
            icon="folder"
            title={t("files.noSpace")}
            detail={t("spaceFilesTab.publishAFileToShareItWith")}
          />
        ))}
      {query.hasNextPage && (
        <Button
          disabled={query.isFetchingNextPage}
          onClick={() => void query.fetchNextPage()}
        >
          {t("files.more")}
        </Button>
      )}
    </>
  );
}

function SpaceItem({
  scope,
  entry,
  writable,
  canDelete,
  account,
}: {
  scope: Scope;
  entry: Schema<"SpaceFilePath">;
  writable: boolean;
  canDelete: boolean;
  account: string;
}) {
  const { t } = useLocale();
  const [expanded, setExpanded] = useState(false);
  const [upload, setUpload] = useState<Schema<"SpaceFilePath">>();
  const [remove, setRemove] = useState(false);
  const action = useAction();
  const path = { ...scope, path_id: entry.path_id };
  const detail = useQuery({
    queryKey: workspaceKey(scope, "files", "space", entry.path_id),
    enabled: expanded,
    queryFn: async ({ signal }) =>
      required(
        await api.GET(`${spaceFilesApi}/{path_id}`, {
          params: { path },
          signal,
        }),
      ),
  });
  const current = readable(detail);
  const version = current?.current_version;
  const index = entry.canonical_path.lastIndexOf("/");
  const name = entry.canonical_path.slice(index + 1);
  const directory = index >= 0 ? entry.canonical_path.slice(0, index + 1) : "";
  return (
    <li className="space-file-item">
      <button
        type="button"
        className="space-file-row"
        aria-haspopup="dialog"
        onClick={() => setExpanded(true)}
      >
        <span className="file-mark">
          <Icon name="file" />
        </span>
        <span className="file-name">
          <strong>
            <bdi dir="ltr">{name}</bdi>
          </strong>
          {directory && (
            <code className="muted" dir="ltr">
              {directory}
            </code>
          )}
        </span>
        <bdi className="space-file-version mono muted" dir="ltr">
          r{entry.revision}
        </bdi>
        <Icon name="chevron" className="file-chevron" />
      </button>
      {expanded && (
        <Dialog
          open
          title={name}
          close={() => setExpanded(false)}
          kind="file-details"
          dismissible={!action.pending}
        >
          <p className="muted">
            <code dir="ltr">{entry.canonical_path}</code>
          </p>
          <ErrorState error={detail.error} />
          {detail.isPending && (
            <Skeleton label={t("spaceFilesTab.loadingFile")} />
          )}
          {version && current && (
            <div className="stack">
              <h3>{t("spaceFilesTab.currentVersion")}</h3>
              <SpaceVersionFacts version={version} />
              <div className="row collab-wrap">
                <Button
                  disabled={action.pending}
                  onClick={() =>
                    void action.run(() =>
                      downloadVersion(scope, entry.path_id, version.version_id),
                    )
                  }
                >
                  {t("spaceFilesTab.downloadCurrentVersion")}
                </Button>
                {writable && (
                  <Button
                    disabled={current.revision < entry.revision}
                    onClick={() => setUpload(current)}
                  >
                    {t("spaceFilesTab.uploadNewVersion")}
                  </Button>
                )}
                {canDelete && (
                  <Button
                    variant="quiet"
                    disabled={current.revision < entry.revision}
                    onClick={() => setRemove(true)}
                  >
                    {t("spaceFilesTab.deletePath")}
                  </Button>
                )}
              </div>
              {writable && upload && (
                <Upload
                  scope={scope}
                  account={account}
                  current={upload}
                  close={() => setUpload(undefined)}
                />
              )}
              {canDelete && remove && (
                <RevisionDelete
                  revision={current.revision}
                  latestRevision={Math.max(current.revision, entry.revision)}
                  close={() => setRemove(false)}
                  title={t("spaceFilesTab.deleteSpaceFile")}
                  label={t("spaceFilesTab.deletePath")}
                  refresh={() => refreshFiles(scope)}
                  remove={async (revision) => {
                    required(
                      await api.DELETE(`${spaceFilesApi}/{path_id}`, {
                        params: {
                          path,
                          query: { expected_revision: revision },
                        },
                      }),
                    );
                    setExpanded(false);
                  }}
                >
                  <p>
                    {t("files.confirmDeletePath", {
                      path: current.canonical_path,
                      revision: current.revision,
                    })}
                  </p>
                </RevisionDelete>
              )}
              <ErrorState error={action.error} />
            </div>
          )}
        </Dialog>
      )}
    </li>
  );
}
