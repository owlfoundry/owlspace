import { formatBytes } from "../../api/format";
import { ActionMenu } from "../../components/ui/ActionMenu";
import { languageTag } from "../../i18n/locale";
import { useLocale } from "../../i18n/provider";
import { useInfiniteQuery, useQuery } from "@tanstack/react-query";
import { useId, useState, useSyncExternalStore } from "react";
import { Link } from "react-router";
import {
  attachmentPreview,
  attachmentUsageOptions,
  downloadAttachment,
} from "../../api/attachments";
import { channelsOptions, isDm } from "../../api/discussions";
import {
  chatFilesAccess,
  chatFilesKey,
  visibleChatFiles,
} from "../../api/workspace-cache";
import { ApiError, api, queryClient, required } from "../../api/session";
import { readable, workspaceApi, type Scope } from "../../api/workspace";
import {
  Button,
  EmptyState,
  ErrorState,
  Icon,
  Pill,
  Skeleton,
} from "../../components/ui";
import { useAttachmentRemoval } from "../../components/AttachmentRemoval";
import { useAction } from "../../components/ui/action";
import {
  writablePromoteTargets,
  type PromoteOrg,
} from "../../api/space-files-model";
import { type Attachment, refreshFiles } from "./model";
import { FileMark } from "./FileMark";
import { AttachmentIllustration } from "./FileGuides";
import { Promotion } from "./PromoteDialog";

export function ChatFilesTab({
  scope,
  org,
  root,
  workspace,
  account,
  transfers,
}: {
  scope: Scope;
  org: PromoteOrg;
  root: string;
  workspace: string;
  account: string;
  transfers: boolean;
}) {
  const { locale, t } = useLocale();
  const channels = readable(useQuery(channelsOptions(scope)));
  const storage = useQuery({
    ...attachmentUsageOptions(scope),
    enabled: transfers,
  });
  // A new tab visit starts without any attachment data from an older observer.
  const view = useId();
  const access = chatFilesAccess(queryClient, scope);
  const generation = useSyncExternalStore(access.subscribe, access.snapshot);
  const query = useInfiniteQuery({
    queryKey: chatFilesKey(scope, view),
    gcTime: 0,
    meta: { clearOnAccessLoss: true },
    initialPageParam: "",
    queryFn: async ({ pageParam, signal }) => {
      const generation = access.snapshot();
      const page = required(
        await api.GET(`${workspaceApi}/attachments`, {
          params: {
            path: scope,
            query: pageParam ? { cursor: pageParam } : {},
          },
          signal,
          cache: "no-store",
        }),
      );
      return { ...page, generation };
    },
    getNextPageParam: (page) => page.next_cursor ?? undefined,
  });
  const authorized = visibleChatFiles(query, generation);
  const files = query.data?.pages.flatMap((page) => page.items);
  const visible = authorized !== undefined;
  const usage = readable(storage)?.chat_files;
  const canPromote =
    writablePromoteTargets(org, scope.workspace).scopes.length > 0;
  function source(file: Attachment) {
    if (file.owner_kind === "card_comment")
      return `${root}/cards/${file.card_id}#comment-${file.comment_id}`;
    const channel = channels?.find(({ id }) => id === file.channel_id);
    return `${root}/${channel && isDm(channel.kind) ? "dms" : "channels"}/${file.channel_id}?message=${file.message_id}`;
  }
  function isPrivateSource(file: Attachment) {
    if (file.owner_kind === "card_comment") return false;
    const channel = channels?.find(({ id }) => id === file.channel_id);
    return channel ? channel.kind !== "public" : true;
  }
  return (
    <>
      {usage && (
        <p className="meta">
          {t("chatFilesTab.visibleUsage")} {formatBytes(usage.used, locale)}{" "}
          {t("chatFilesTab.organizationPool")}{" "}
          {formatBytes(usage.limit, locale)} ·{" "}
          {usage.retention_seconds == null
            ? t("chatFilesTab.noTimeBasedExpiry")
            : t("files.retentionHours", {
                count: Math.ceil(usage.retention_seconds / 3600),
              })}
        </p>
      )}
      {!visible && !query.isError && <Skeleton label={t("files.loading")} />}
      <ErrorState
        error={query.error}
        again={() => void query.refetch({ cancelRefetch: false })}
      />
      {files &&
        (files.length ? (
          <ul className="collab-list collection-list" hidden={!visible}>
            {files.map((file) => (
              <AttachmentRow
                key={file.id}
                visible={visible}
                scope={scope}
                org={org}
                file={file}
                workspace={workspace}
                account={account}
                canPromote={canPromote}
                privateSource={isPrivateSource(file)}
                transfers={transfers}
                sourceLink={source(file)}
                refresh={() => refreshFiles(scope)}
              />
            ))}
          </ul>
        ) : (
          visible &&
          !query.hasNextPage && (
            <EmptyState
              icon="chat"
              illustration={transfers && <AttachmentIllustration />}
              title={t("files.noChat")}
              detail={t(
                transfers
                  ? "chatFilesTab.attachmentSources"
                  : "files.notConfigured",
              )}
            />
          )
        ))}
      {authorized && query.hasNextPage && (
        <Button
          disabled={query.isFetchingNextPage}
          onClick={() => void query.fetchNextPage({ cancelRefetch: false })}
        >
          {t("files.more")}
        </Button>
      )}
    </>
  );
}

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

export function AttachmentRow({
  scope,
  org,
  file,
  workspace,
  account,
  canPromote,
  refresh,
  privateSource,
  sourceLink,
  visible = true,
  transfers = true,
}: {
  scope: Scope;
  org?: PromoteOrg | undefined;
  file: Attachment;
  workspace: string;
  account: string;
  canPromote: boolean;
  refresh: () => Promise<unknown>;
  privateSource?: boolean;
  sourceLink?: string | undefined;
  visible?: boolean;
  transfers?: boolean;
}) {
  const { t, locale } = useLocale();
  const [preview, setPreview] = useState<string>();
  const [promoteFile, setPromoteFile] = useState<Attachment>();
  const removal = useAttachmentRemoval(scope, file, refresh, () =>
    setPreview(undefined),
  );
  const action = useAction();
  const canTransfer = transfers && file.available;
  const format = imageTypes.includes(file.content_type)
    ? "image"
    : audioTypes.includes(file.content_type)
      ? "audio"
      : videoTypes.includes(file.content_type)
        ? "video"
        : null;
  const content = visible ? (
    <>
      <div className="attachment-row">
        <FileMark name={file.filename} contentType={file.content_type} />
        <div className="collab-name">
          <strong>{file.filename}</strong>
          <span className="meta">
            {formatBytes(file.size_bytes, locale)} ·{" "}
            {new Intl.DateTimeFormat(languageTag(locale), {
              dateStyle: "medium",
            }).format(new Date(file.created_at))}
          </span>
          {!file.available && <Pill>{t("files.unavailable")}</Pill>}
        </div>
        <div className="row collab-wrap">
          {sourceLink && <Link to={sourceLink}>{t("files.viewSource")}</Link>}
          {canTransfer && (
            <Button
              disabled={action.pending}
              size="sm"
              variant="quiet"
              aria-label={t("common.download")}
              tooltip={t("common.download")}
              icon={<Icon name="download" />}
              onClick={() =>
                void action.run(() => downloadAttachment(scope, file.id))
              }
            />
          )}
          {((canTransfer && (format || canPromote)) || removal.canRemove) && (
            <ActionMenu label={t("common.moreActions")}>
              {canTransfer && format && (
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
                              throw new Error(t("validation.inlinePreview"), {
                                cause: error,
                              });
                            throw error;
                          }
                        })
                  }
                >
                  {preview
                    ? t("chatFilesTab.closePreview")
                    : t("chatFilesTab.preview")}
                </Button>
              )}
              {canTransfer && canPromote && (
                <Button variant="quiet" onClick={() => setPromoteFile(file)}>
                  {t("files.promote")}
                </Button>
              )}
              {removal.trigger}
            </ActionMenu>
          )}
        </div>
      </div>
      {canTransfer && preview && format === "image" && (
        <img
          className="collab-preview"
          src={preview}
          alt={file.filename}
          referrerPolicy="no-referrer"
        />
      )}
      {canTransfer && preview && format === "audio" && (
        <audio className="collab-preview" src={preview} controls />
      )}
      {canTransfer && preview && format === "video" && (
        <video className="collab-preview" src={preview} controls />
      )}
      <ErrorState error={action.error} />
      {removal.dialog}
    </>
  ) : null;
  return (
    <li className="collab-item attachment-item" hidden={!visible}>
      {content}
      {promoteFile && canTransfer && (
        <Promotion
          key={promoteFile.id}
          org={
            org ?? {
              organization_id: scope.org,
              name: "",
              role: "viewer",
              suspended: false,
              workspaces: [
                {
                  workspace_id: scope.workspace,
                  name: workspace,
                  effective_role: canPromote ? "member" : "viewer",
                  lifecycle: "active",
                },
              ],
            }
          }
          currentWorkspaceId={scope.workspace}
          account={account}
          source={{
            kind: "attachment",
            scope,
            file: promoteFile,
            privateSource: privateSource ?? true,
          }}
          close={() => setPromoteFile(undefined)}
          visible={visible}
        />
      )}
    </li>
  );
}
