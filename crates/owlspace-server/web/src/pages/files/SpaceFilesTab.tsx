import { useInfiniteQuery, useQuery } from "@tanstack/react-query";
import { useState, type ReactNode } from "react";
import {
  deleteSpaceFile,
  downloadVersion,
  getSpaceFile,
  listSpaceFiles,
} from "../../api/files";
import { formatBytes } from "../../api/format";
import { fileFolders, publishableFolders } from "../../api/page-paths";
import { type Schema } from "../../api/session";
import {
  spaceDriveQueryKey,
  writablePromoteTargets,
  type SpaceDriveTarget,
} from "../../api/space-files-model";
import { readable } from "../../api/workspace";
import {
  Button,
  Dialog,
  EmptyState,
  ErrorState,
  Icon,
  Pill,
  SegmentedControl,
  Skeleton,
} from "../../components/ui";
import { useAction } from "../../components/ui/action";
import { RevisionDelete } from "../../components/ui/RevisionDialogs";
import { useLocale } from "../../i18n/provider";
import type { Org, Workspace } from "../../routes";
import { refreshSpaceDrive } from "./model";
import { FileMark } from "./FileMark";
import { HostedPages } from "./HostedPages";
import { PublishPageDialog, type PublishSource } from "./PublishPageDialog";
import { VersionsIllustration } from "./FileGuides";
import { Promotion, type PromoteSource } from "./PromoteDialog";
import { Upload } from "./UploadDialog";
import { ZipDownloadDialog, type ZipSelection } from "./ZipDownloadDialog";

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
  drive,
  driveName,
  org,
  workspace,
  account,
  writable,
  uploadTools,
  canDelete,
  pagesPath,
  personalUsage,
  personalUsageError,
  retryPersonalUsage,
}: {
  drive: SpaceDriveTarget;
  driveName: string;
  org: Org;
  workspace: Workspace;
  account: string;
  writable: boolean;
  uploadTools: ReactNode;
  canDelete: boolean;
  pagesPath: string | undefined;
  personalUsage?: Schema<"StorageUsage"> | undefined;
  personalUsageError?: unknown;
  retryPersonalUsage?: (() => void) | undefined;
}) {
  const { locale, t } = useLocale();
  const [showPages, setShowPages] = useState(false);
  const [publish, setPublish] = useState<PublishSource>();
  const [selected, setSelected] = useState<Set<string>>(() => new Set());
  const [zip, setZip] = useState<ZipSelection>();
  const pageScope =
    writable && drive.scope === "workspace" && pagesPath
      ? {
          org: drive.org,
          workspace: drive.workspace,
          account,
          basePath: pagesPath,
        }
      : undefined;
  const query = useInfiniteQuery({
    queryKey: spaceDriveQueryKey(drive),
    meta: { clearOnAccessLoss: true },
    initialPageParam: "",
    queryFn: ({ pageParam, signal }) =>
      listSpaceFiles(drive, pageParam || undefined, signal),
    getNextPageParam: (page) => page.next_after ?? undefined,
  });
  const files = readable(query)?.pages.flatMap((page) => page.paths);
  const paths = files?.map((file) => file.canonical_path) ?? [];
  const canPublishFolders = new Set(publishableFolders(paths));
  const selectedFiles =
    files?.filter((file) => selected.has(file.path_id)) ?? [];
  const canPromote =
    writablePromoteTargets(org, workspace.workspace_id).scopes.length > 0;
  const waitingForUsage =
    drive.scope === "personal" && !personalUsage && !personalUsageError;
  const personalFull =
    personalUsage?.limit != null &&
    personalUsage.used + personalUsage.reserved >= personalUsage.limit;
  const showVersions = writable && !personalFull;
  const personalOverQuota =
    personalUsage?.limit != null &&
    personalUsage.limit > 0 &&
    personalUsage.used > personalUsage.limit;

  const emptyTitle =
    drive.scope === "organization"
      ? t("files.noOrganization")
      : drive.scope === "personal"
        ? t("files.noPersonal")
        : t("files.noSpace");
  const emptyDetail =
    drive.scope === "organization"
      ? t(
          writable
            ? "spaceFilesTab.organizationEmptyAdmin"
            : "spaceFilesTab.organizationEmptyReader",
        )
      : drive.scope === "personal"
        ? t(
            personalUsage?.limit === 0
              ? "spaceFilesTab.personalEmptyDisabled"
              : showVersions
                ? "spaceFilesTab.personalEmpty"
                : "spaceFilesTab.personalEmptyReader",
          )
        : t(
            writable
              ? "spaceFilesTab.workspaceEmpty"
              : "spaceFilesTab.workspaceEmptyReader",
          );

  const view = pageScope && (
    <SegmentedControl
      label={t("pages.view")}
      value={showPages ? "pages" : "files"}
      options={[
        { value: "files", label: t("nav.files") },
        { value: "pages", label: t("pages.title") },
      ]}
      onChange={(next) => setShowPages(next === "pages")}
    />
  );
  if (pageScope && showPages) {
    return (
      <>
        {view}
        <HostedPages scope={pageScope} />
      </>
    );
  }

  return (
    <>
      <div className="files-action-bar">
        {view}
        {uploadTools}
        {selectedFiles.length > 0 && (
          <Button onClick={() => setZip({ files: selectedFiles })}>
            {t("fileZip.selected", { count: selectedFiles.length })}
          </Button>
        )}
      </div>
      {zip && (
        <ZipDownloadDialog
          drive={drive}
          account={account}
          selection={zip}
          close={() => setZip(undefined)}
        />
      )}
      {drive.scope === "organization" && !writable && (
        <p className="meta">{t("spaceFilesTab.organizationReadOnly")}</p>
      )}
      {drive.scope === "personal" && personalUsage && (
        <p className="meta files-usage-summary">
          <span>
            {personalUsage.limit == null
              ? t("files.personalUsageUnlimited", {
                  used: formatBytes(personalUsage.used, locale),
                })
              : personalUsage.limit === 0
                ? t("files.personalUsageDisabled", {
                    used: formatBytes(personalUsage.used, locale),
                  })
                : t("files.personalUsageLimited", {
                    used: formatBytes(personalUsage.used, locale),
                    limit: formatBytes(personalUsage.limit, locale),
                  })}
            {personalUsage.reserved > 0
              ? ` · ${t("storage.reservedCount", {
                  reserved: formatBytes(personalUsage.reserved, locale),
                })}`
              : ""}
          </span>
          {personalOverQuota && (
            <Pill tone="warning">{t("storage.overQuota")}</Pill>
          )}
        </p>
      )}
      {drive.scope === "personal" && personalUsageError != null && (
        <ErrorState
          error={personalUsageError}
          {...(retryPersonalUsage ? { again: retryPersonalUsage } : {})}
        />
      )}
      {(query.isPending ||
        (query.isSuccess && !files?.length && waitingForUsage)) && (
        <Skeleton label={t("files.loading")} />
      )}
      <ErrorState
        error={query.error}
        again={() => void query.refetch({ cancelRefetch: false })}
      />
      {files &&
        (files.length ? (
          <ul className="collab-list space-file-list collection-list">
            {fileFolders(paths).map((path) => (
              <li key={`folder:${path}`} className="pages-folder-row">
                <span className="file-mark">
                  <Icon name="folder" />
                </span>
                <span className="file-name">
                  <strong>
                    <bdi dir="ltr">{path}/</bdi>
                  </strong>
                </span>
                <div className="row collab-wrap files-folder-actions">
                  <Button
                    variant="quiet"
                    aria-haspopup="dialog"
                    onClick={() => setZip({ folder: path })}
                  >
                    {t("fileZip.title")}
                  </Button>
                  {pageScope && canPublishFolders.has(path) && (
                    <Button
                      variant="quiet"
                      aria-haspopup="dialog"
                      onClick={() =>
                        setPublish({ path, kind: "website", directory: true })
                      }
                    >
                      {t("pages.publish")}
                    </Button>
                  )}
                </div>
              </li>
            ))}
            {files.map((entry) => (
              <SpaceItem
                key={entry.path_id}
                drive={drive}
                driveName={driveName}
                org={org}
                workspace={workspace}
                entry={entry}
                account={account}
                writable={writable}
                canDelete={canDelete}
                canPromote={canPromote}
                selected={selected.has(entry.path_id)}
                select={(checked) =>
                  setSelected((previous) => {
                    const next = new Set(previous);
                    if (checked) next.add(entry.path_id);
                    else next.delete(entry.path_id);
                    return next;
                  })
                }
                publish={
                  pageScope && /\.(?:md|html?)$/i.test(entry.canonical_path)
                    ? () =>
                        setPublish({
                          path: entry.canonical_path,
                          kind: /\.md$/i.test(entry.canonical_path)
                            ? "markdown"
                            : "website",
                        })
                    : undefined
                }
              />
            ))}
          </ul>
        ) : (
          query.isSuccess &&
          !query.hasNextPage &&
          !waitingForUsage &&
          !personalUsageError && (
            <EmptyState
              icon="folder"
              illustration={
                showVersions && <VersionsIllustration scope={drive.scope} />
              }
              title={emptyTitle}
              detail={emptyDetail}
            />
          )
        ))}
      {pageScope && publish && (
        <PublishPageDialog
          scope={pageScope}
          source={publish}
          close={() => setPublish(undefined)}
        />
      )}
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
  drive,
  driveName,
  org,
  workspace,
  entry,
  writable,
  canDelete,
  canPromote,
  account,
  publish,
  selected,
  select,
}: {
  drive: SpaceDriveTarget;
  driveName: string;
  org: Org;
  workspace: Workspace;
  entry: Schema<"SpaceFilePath">;
  writable: boolean;
  canDelete: boolean;
  canPromote: boolean;
  account: string;
  publish: (() => void) | undefined;
  selected: boolean;
  select: (_value: boolean) => void;
}) {
  const { t } = useLocale();
  const [expanded, setExpanded] = useState(false);
  const [upload, setUpload] = useState<Schema<"SpaceFilePath">>();
  const [promoteSource, setPromoteSource] =
    useState<Extract<PromoteSource, { kind: "space" }>>();
  const [remove, setRemove] = useState(false);
  const action = useAction();
  const detail = useQuery({
    queryKey: spaceDriveQueryKey(drive, entry.path_id),
    meta: { clearOnAccessLoss: true },
    enabled: expanded,
    queryFn: ({ signal }) => getSpaceFile(drive, entry.path_id, signal),
  });
  const current = readable(detail);
  const version = current?.current_version;
  const index = entry.canonical_path.lastIndexOf("/");
  const name = entry.canonical_path.slice(index + 1);
  const directory = index >= 0 ? entry.canonical_path.slice(0, index + 1) : "";
  const driveBadge =
    drive.scope === "organization"
      ? t("files.scopeOrganization")
      : drive.scope === "personal"
        ? t("files.scopePersonal")
        : t("files.scopeWorkspace");

  return (
    <li className="space-file-item">
      <div className="space-publishable-row">
        <input
          className="file-select"
          type="checkbox"
          aria-label={t("fileZip.select", { path: entry.canonical_path })}
          checked={selected}
          onChange={(event) => select(event.currentTarget.checked)}
        />
        <button
          type="button"
          className="space-file-row"
          aria-haspopup="dialog"
          onClick={() => setExpanded(true)}
        >
          <FileMark name={name} />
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
        {publish && (
          <Button variant="quiet" aria-haspopup="dialog" onClick={publish}>
            {t("pages.publish")}
          </Button>
        )}
      </div>
      {expanded && (
        <Dialog
          open
          title={name}
          close={() => {
            setExpanded(false);
            setPromoteSource(undefined);
          }}
          kind="file-details"
          dismissible={!action.pending}
        >
          <div className="file-drawer-meta">
            <Pill>{driveBadge}</Pill>
            <code className="muted" dir="ltr">
              {entry.canonical_path}
            </code>
          </div>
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
                      downloadVersion(drive, entry.path_id, version.version_id),
                    )
                  }
                >
                  {t("spaceFilesTab.downloadCurrentVersion")}
                </Button>
                {canPromote && (
                  <Button
                    disabled={action.pending}
                    onClick={() =>
                      setPromoteSource({
                        kind: "space",
                        drive,
                        path: current.canonical_path,
                        pathId: entry.path_id,
                        versionId: version.version_id,
                      })
                    }
                  >
                    {t("files.promoteSpaceFile")}
                  </Button>
                )}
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
                    variant="quiet-danger"
                    disabled={current.revision < entry.revision}
                    onClick={() => setRemove(true)}
                  >
                    {t("spaceFilesTab.deletePath")}
                  </Button>
                )}
              </div>
              {writable && upload && (
                <Upload
                  drive={drive}
                  driveName={driveName}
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
                  refresh={() => refreshSpaceDrive(drive)}
                  remove={async (revision) => {
                    await deleteSpaceFile(drive, entry.path_id, revision);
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
          {canPromote && promoteSource && (
            <Promotion
              key={`${promoteSource.pathId}:${promoteSource.versionId}`}
              org={org}
              currentWorkspaceId={workspace.workspace_id}
              account={account}
              source={promoteSource}
              close={() => setPromoteSource(undefined)}
            />
          )}
        </Dialog>
      )}
    </li>
  );
}
