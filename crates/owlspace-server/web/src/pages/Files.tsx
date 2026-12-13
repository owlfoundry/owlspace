import { useInfiniteQuery, useQuery } from "@tanstack/react-query";
import { useRef, useState } from "react";
import { Link, useSearchParams } from "react-router";
import { channelsOptions, isDm } from "../api/discussions";
import { workspacePath } from "../routes";
import {
  attachmentApi,
  attachmentPreview,
  downloadAttachment,
  removeAttachment,
} from "../api/attachments";
import {
  downloadVersion,
  fileRevision,
  publishFile,
  spaceFilesApi,
} from "../api/files";
import {
  ApiError,
  api,
  queryClient,
  required,
  sessionProof,
  type Schema,
} from "../api/session";
import {
  readable,
  workspaceApi,
  workspaceKey,
  type Scope,
} from "../api/workspace";
import {
  Button,
  Dialog,
  EmptyState,
  ErrorState,
  Field,
  Input,
  Pill,
  Skeleton,
} from "../components/ui/Primitives";
import { field, isRevisionConflict, useAction } from "../components/ui/action";
import { RevisionDelete } from "../components/ui/RevisionDialogs";
import { isReadOnly, WorkspaceHeading, type WorkspaceProps } from "./Workspace";

type Attachment = Schema<"Attachment">;
const imageTypes = [
  "image/png",
  "image/jpeg",
  "image/gif",
  "image/webp",
  "image/avif",
];
const audioTypes = [
  "audio/mpeg",
  "audio/ogg",
  "audio/wav",
  "audio/webm",
  "audio/mp4",
];
const videoTypes = ["video/mp4", "video/webm", "video/ogg"];
const byteUnits = ["B", "KiB", "MiB", "GiB", "TiB", "PiB"] as const;
const byteNumber = new Intl.NumberFormat(undefined, {
  maximumFractionDigits: 1,
});
function bytes(value: number) {
  let unit = 0;
  while (value >= 1024 && unit < byteUnits.length - 1) {
    value /= 1024;
    unit += 1;
  }
  return `${byteNumber.format(value)} ${byteUnits[unit]}`;
}
const refreshFiles = (scope: Scope) =>
  queryClient.invalidateQueries({ queryKey: workspaceKey(scope, "files") });

export function AttachmentRow({
  scope,
  file,
  workspace,
  account,
  canPromote,
  canDelete,
  refresh,
  privateSource,
  sourceLink,
}: {
  scope: Scope;
  file: Attachment;
  workspace: string;
  account: string;
  canPromote: boolean;
  canDelete: boolean;
  refresh: () => Promise<unknown>;
  privateSource?: boolean;
  sourceLink?: string | undefined;
}) {
  const [preview, setPreview] = useState<string>();
  const [promote, setPromote] = useState(false);
  const [remove, setRemove] = useState(false);
  const action = useAction();
  const format = imageTypes.includes(file.content_type)
    ? "image"
    : audioTypes.includes(file.content_type)
      ? "audio"
      : videoTypes.includes(file.content_type)
        ? "video"
        : null;
  return (
    <li className="collab-item">
      <div className="row spread collab-wrap">
        <div className="collab-name">
          <strong>{file.filename}</strong>
          <span className="meta">
            {bytes(file.size_bytes)} ·{" "}
            {new Date(file.created_at).toLocaleDateString()}
            {!file.available && " · Unavailable"}
          </span>
        </div>
        <div className="row collab-wrap">
          {sourceLink && <Link to={sourceLink}>View source</Link>}
          {file.available && (
            <>
              <Button
                disabled={action.pending}
                onClick={() =>
                  void action.run(() => downloadAttachment(scope, file.id))
                }
              >
                Download
              </Button>
              {format && (
                <Button
                  disabled={action.pending}
                  onClick={() =>
                    preview
                      ? setPreview(undefined)
                      : void action.run(async () => {
                          try {
                            setPreview(await attachmentPreview(scope, file.id));
                          } catch (error) {
                            if (
                              error instanceof ApiError &&
                              error.status === 400
                            )
                              throw new Error(
                                "Inline preview is unavailable on this deployment. You can still download the file.",
                                { cause: error },
                              );
                            throw error;
                          }
                        })
                  }
                >
                  {preview ? "Close preview" : "Preview"}
                </Button>
              )}
              {canPromote && (
                <Button variant="quiet" onClick={() => setPromote(true)}>
                  Promote to Space Files
                </Button>
              )}
              {canDelete && (
                <Button variant="quiet" onClick={() => setRemove(true)}>
                  Remove
                </Button>
              )}
            </>
          )}
        </div>
      </div>
      {file.available && preview && format === "image" && (
        <img
          className="collab-preview"
          src={preview}
          alt={file.filename}
          referrerPolicy="no-referrer"
        />
      )}
      {file.available && preview && format === "audio" && (
        <audio className="collab-preview" src={preview} controls />
      )}
      {file.available && preview && format === "video" && (
        <video className="collab-preview" src={preview} controls />
      )}
      <ErrorState error={action.error} />
      {promote && file.available && (
        <Promotion
          scope={scope}
          file={file}
          account={account}
          workspace={workspace}
          privateSource={privateSource ?? true}
          close={() => setPromote(false)}
        />
      )}
      <Dialog
        open={remove}
        title="Remove Chat File"
        close={() => setRemove(false)}
        dismissible={!action.pending}
      >
        <p>
          Remove the bytes for <strong>{file.filename}</strong>? Its metadata
          remains in the discussion.
        </p>
        <ErrorState error={action.error} />
        <Button
          disabled={action.pending}
          onClick={() =>
            void action.run(async () => {
              await removeAttachment(
                scope,
                file.id,
                file.owner_kind === "channel_message"
                  ? file.message_revision
                  : file.comment_revision,
              );
              setRemove(false);
              setPreview(undefined);
              await refresh();
            })
          }
        >
          Remove file
        </Button>
      </Dialog>
    </li>
  );
}

function Promotion({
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

function Upload({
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
          if (conflicted) return;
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
        {current ? (
          <p>
            <code>{current.canonical_path}</code> · revision {current.revision}
          </p>
        ) : (
          <Field label="Workspace-relative path">
            <Input name="path" required />
          </Field>
        )}
        <Field label="File">
          <Input name="file" type="file" required />
        </Field>
        {conflicted ? (
          <p role="alert">
            This file changed. Close this dialog and reopen it to review the
            current revision before uploading.
          </p>
        ) : (
          <ErrorState error={action.error} />
        )}
        <Button
          variant="primary"
          type="submit"
          disabled={action.pending || conflicted}
        >
          {action.pending ? "Uploading…" : "Publish file"}
        </Button>
      </form>
    </Dialog>
  );
}

export function SpaceVersionFacts({
  version,
}: {
  version: Schema<"SpaceFileVersion">;
}) {
  return (
    <dl className="collab-facts">
      <dt>Version ID</dt>
      <dd>
        <code>{version.version_id}</code>
      </dd>
      <dt>Size</dt>
      <dd>{bytes(version.size_bytes)}</dd>
      <dt>Type</dt>
      <dd>{version.content_type}</dd>
      <dt>SHA-256</dt>
      <dd>
        <code>{version.sha256}</code>
      </dd>
    </dl>
  );
}

function SpaceItem({
  scope,
  entry,
  writable,
  account,
}: {
  scope: Scope;
  entry: Schema<"SpaceFilePath">;
  writable: boolean;
  account: string;
}) {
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
  return (
    <li className="collab-item">
      <div className="row spread collab-wrap">
        <div className="collab-name">
          <strong>{entry.canonical_path}</strong>
          <span className="meta">Revision {entry.revision}</span>
        </div>
        <Button onClick={() => setExpanded(!expanded)} aria-expanded={expanded}>
          {expanded ? "Hide details" : "File details"}
        </Button>
      </div>
      {expanded && (
        <>
          <ErrorState error={detail.error} />
          {detail.isPending && <Skeleton label="Loading file" />}
          {version && current && (
            <div className="stack">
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
                  Download current version
                </Button>
                {writable && (
                  <>
                    <Button
                      disabled={current.revision < entry.revision}
                      onClick={() => setUpload(current)}
                    >
                      Upload new version
                    </Button>
                    <Button
                      variant="quiet"
                      disabled={current.revision < entry.revision}
                      onClick={() => setRemove(true)}
                    >
                      Delete path
                    </Button>
                  </>
                )}
              </div>
              {upload && (
                <Upload
                  scope={scope}
                  account={account}
                  current={upload}
                  close={() => setUpload(undefined)}
                />
              )}
              {remove && (
                <RevisionDelete
                  revision={current.revision}
                  latestRevision={Math.max(current.revision, entry.revision)}
                  close={() => setRemove(false)}
                  title="Delete Space File"
                  label="Delete path"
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
                  }}
                >
                  <p>
                    Delete <strong>{current.canonical_path}</strong> at revision{" "}
                    {current.revision}? Pinned versions remain available to
                    their authorized readers.
                  </p>
                </RevisionDelete>
              )}
              <ErrorState error={action.error} />
            </div>
          )}
        </>
      )}
    </li>
  );
}

export function Files({
  org,
  workspace,
  tenancy,
  account,
}: WorkspaceProps & { account: string }) {
  const scope = { org: org.organization_id, workspace: workspace.workspace_id };
  const writable =
    !isReadOnly(org, workspace) && workspace.effective_role !== "viewer";
  const [params, setParams] = useSearchParams();
  const chat = params.get("show") === "chat";
  const root = workspacePath(tenancy, org, workspace);
  const channelList = useQuery({ ...channelsOptions(scope), enabled: chat });
  function source(file: Attachment) {
    if (file.owner_kind === "card_comment")
      return `${root}/cards/${file.card_id}`;
    const channel = readable(channelList)?.find(
      ({ id }) => id === file.channel_id,
    );
    return (
      channel &&
      `${root}/${isDm(channel.kind) ? "dms" : "channels"}/${channel.id}?message=${file.message_id}`
    );
  }
  const [upload, setUpload] = useState(false);
  const storage = useQuery({
    queryKey: workspaceKey(scope, "files", "usage"),
    queryFn: async ({ signal }) =>
      required(
        await api.GET(`${workspaceApi}/usage`, {
          params: { path: scope },
          signal,
        }),
      ),
  });
  const permanent = useInfiniteQuery({
    queryKey: workspaceKey(scope, "files", "space"),
    enabled: !chat,
    initialPageParam: "",
    queryFn: async ({ pageParam, signal }) =>
      required(
        await api.GET(spaceFilesApi, {
          signal,
          params: { path: scope, query: pageParam ? { after: pageParam } : {} },
        }),
      ),
    getNextPageParam: (page) => page.next_after ?? undefined,
  });
  const temporary = useInfiniteQuery({
    queryKey: workspaceKey(scope, "files", "chat"),
    enabled: chat,
    initialPageParam: "",
    queryFn: async ({ pageParam, signal }) =>
      required(
        await api.GET(`${workspaceApi}/attachments`, {
          signal,
          params: {
            path: scope,
            query: pageParam ? { cursor: pageParam } : {},
          },
        }),
      ),
    getNextPageParam: (page) => page.next_cursor ?? undefined,
  });
  const space = readable(permanent)?.pages.flatMap((page) => page.paths);
  const files = readable(temporary)?.pages.flatMap((page) => page.items);
  const usage = readable(storage)?.chat_files;
  const visible = chat ? temporary : permanent;
  return (
    <div className="collab-surface">
      <WorkspaceHeading
        title="Files"
        detail="Versioned Workspace files and temporary discussion attachments."
      >
        {!chat && writable && (
          <Button variant="primary" onClick={() => setUpload(true)}>
            Upload file
          </Button>
        )}
      </WorkspaceHeading>
      <nav aria-label="File type" className="collab-tabs row">
        <Button
          variant="quiet"
          aria-pressed={!chat}
          onClick={() => setParams({})}
        >
          Space Files
        </Button>
        <Button
          variant="quiet"
          aria-pressed={chat}
          onClick={() => setParams({ show: "chat" })}
        >
          Chat Files
        </Button>
      </nav>
      <div className="row collab-wrap">
        <Pill>{chat ? "Temporary" : "Versioned"}</Pill>
        <p className="muted">
          {chat
            ? "Files from discussions you can read. Expired or evicted files retain metadata."
            : "Files shared with Workspace readers. Each publication creates an immutable version."}
        </p>
      </div>
      {chat && usage && (
        <p className="meta">
          Visible usage {bytes(usage.used)} · Organization pool{" "}
          {bytes(usage.limit)} ·{" "}
          {usage.retention_seconds == null
            ? "No time-based expiry"
            : `Retention ${Math.ceil(usage.retention_seconds / 3600)} hours`}
        </p>
      )}
      {visible.isPending && <Skeleton label="Loading files" />}
      <ErrorState error={visible.error} />
      {chat &&
        files &&
        (files.length ? (
          <ul className="collab-list">
            {files.map((file) => (
              <AttachmentRow
                key={file.id}
                scope={scope}
                file={file}
                workspace={workspace.name}
                account={account}
                canPromote={writable}
                canDelete={false}
                sourceLink={source(file)}
                refresh={() => refreshFiles(scope)}
              />
            ))}
          </ul>
        ) : (
          <EmptyState
            title="No Chat Files"
            detail="Files shared in readable discussions appear here."
          />
        ))}
      {!chat &&
        space &&
        (space.length ? (
          <ul className="collab-list">
            {space.map((entry) => (
              <SpaceItem
                key={entry.path_id}
                scope={scope}
                entry={entry}
                account={account}
                writable={writable}
              />
            ))}
          </ul>
        ) : (
          <EmptyState
            title="No Space Files"
            detail="Publish a file to share it with this Workspace."
          />
        ))}
      {visible.hasNextPage && (
        <Button
          disabled={visible.isFetchingNextPage}
          onClick={() => void visible.fetchNextPage()}
        >
          Load more files
        </Button>
      )}
      {upload && (
        <Upload
          scope={scope}
          account={account}
          close={() => setUpload(false)}
        />
      )}
    </div>
  );
}
