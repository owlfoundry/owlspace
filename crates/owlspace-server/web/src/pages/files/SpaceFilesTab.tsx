import { useInfiniteQuery, useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { downloadVersion, spaceFilesApi } from "../../api/files";
import { api, required, type Schema } from "../../api/session";
import { readable, workspaceKey, type Scope } from "../../api/workspace";
import {
  Button,
  EmptyState,
  ErrorState,
  Pill,
  Skeleton,
} from "../../components/ui";
import { useAction } from "../../components/ui/action";
import { RevisionDelete } from "../../components/ui/RevisionDialogs";
import { bytes, refreshFiles } from "./model";
import { Upload } from "./UploadDialog";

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

export function SpaceFilesTab({
  scope,
  account,
  writable,
}: {
  scope: Scope;
  account: string;
  writable: boolean;
}) {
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
      <div className="row collab-wrap">
        <Pill>Versioned</Pill>
        <p className="muted">
          Files shared with Workspace readers. Each publication creates an
          immutable version.
        </p>
      </div>
      {query.isPending && <Skeleton label="Loading files" />}
      <ErrorState error={query.error} />
      {files &&
        (files.length ? (
          <ul className="collab-list">
            {files.map((entry) => (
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
      {query.hasNextPage && (
        <Button
          disabled={query.isFetchingNextPage}
          onClick={() => void query.fetchNextPage()}
        >
          Load more files
        </Button>
      )}
    </>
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
