import { ActionMenu } from "../../components/ui/ActionMenu";
import { languageTag } from "../../i18n/locale";
import { useLocale } from "../../i18n/provider";
import { useInfiniteQuery, useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { Link } from "react-router";
import {
  attachmentPreview,
  downloadAttachment,
  removeAttachment,
} from "../../api/attachments";
import { channelsOptions, isDm } from "../../api/discussions";
import { ApiError, api, required } from "../../api/session";
import {
  readable,
  workspaceApi,
  workspaceKey,
  type Scope,
} from "../../api/workspace";
import {
  Button,
  Dialog,
  EmptyState,
  ErrorState,
  Icon,
  Pill,
  Skeleton,
} from "../../components/ui";
import { useAction } from "../../components/ui/action";
import { type Attachment, bytes, refreshFiles } from "./model";
import { Promotion } from "./PromoteDialog";

export function ChatFilesTab({
  scope,
  root,
  workspace,
  account,
  writable,
}: {
  scope: Scope;
  root: string;
  workspace: string;
  account: string;
  writable: boolean;
}) {
  const { t } = useLocale();
  const channels = readable(useQuery(channelsOptions(scope)));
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
  const query = useInfiniteQuery({
    queryKey: workspaceKey(scope, "files", "chat"),
    initialPageParam: "",
    queryFn: async ({ pageParam, signal }) =>
      required(
        await api.GET(`${workspaceApi}/attachments`, {
          params: {
            path: scope,
            query: pageParam ? { cursor: pageParam } : {},
          },
          signal,
        }),
      ),
    getNextPageParam: (page) => page.next_cursor ?? undefined,
  });
  const files = readable(query)?.pages.flatMap((page) => page.items);
  const usage = readable(storage)?.chat_files;
  function source(file: Attachment) {
    if (file.owner_kind === "card_comment")
      return `${root}/cards/${file.card_id}`;
    const channel = channels?.find(({ id }) => id === file.channel_id);
    return (
      channel &&
      `${root}/${isDm(channel.kind) ? "dms" : "channels"}/${channel.id}?message=${file.message_id}`
    );
  }
  return (
    <>
      {usage && (
        <p className="meta">
          {t("chatFilesTab.visibleUsage")} {bytes(usage.used)}{" "}
          {t("chatFilesTab.organizationPool")} {bytes(usage.limit)} ·{" "}
          {usage.retention_seconds == null
            ? t("chatFilesTab.noTimeBasedExpiry")
            : t("files.retentionHours", {
                count: Math.ceil(usage.retention_seconds / 3600),
              })}
        </p>
      )}
      {query.isPending && <Skeleton label={t("files.loading")} />}
      <ErrorState error={query.error} />
      {files &&
        (files.length ? (
          <ul className="collab-list">
            {files.map((file) => (
              <AttachmentRow
                key={file.id}
                scope={scope}
                file={file}
                workspace={workspace}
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
            title={t("files.noChat")}
            detail={t(
              "chatFilesTab.filesSharedInReadableDiscussionsAppearHere",
            )}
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
  const { t, locale } = useLocale();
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
    <li className="collab-item attachment-item">
      <div className="attachment-row">
        <span className="file-mark">
          <Icon name="file" />
        </span>
        <div className="collab-name">
          <strong>{file.filename}</strong>
          <span className="meta">
            {bytes(file.size_bytes)} ·{" "}
            {new Intl.DateTimeFormat(languageTag(locale), {
              dateStyle: "medium",
            }).format(new Date(file.created_at))}
          </span>
          {!file.available && <Pill>{t("files.unavailable")}</Pill>}
        </div>
        <div className="row collab-wrap">
          {sourceLink && <Link to={sourceLink}>{t("files.viewSource")}</Link>}
          {file.available && (
            <>
              <Button
                disabled={action.pending}
                size="sm"
                variant="quiet"
                aria-label={t("common.download")}
                title={t("common.download")}
                icon={<Icon name="download" />}
                onClick={() =>
                  void action.run(() => downloadAttachment(scope, file.id))
                }
              />
              {(format || canPromote || canDelete) && (
                <ActionMenu label={t("common.moreActions")}>
                  {format && (
                    <Button
                      disabled={action.pending}
                      onClick={() =>
                        preview
                          ? setPreview(undefined)
                          : void action.run(async () => {
                              try {
                                setPreview(
                                  await attachmentPreview(scope, file.id),
                                );
                              } catch (error) {
                                if (
                                  error instanceof ApiError &&
                                  error.status === 400
                                )
                                  throw new Error(
                                    t("validation.inlinePreview"),
                                    {
                                      cause: error,
                                    },
                                  );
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
                  {canPromote && (
                    <Button variant="quiet" onClick={() => setPromote(true)}>
                      {t("files.promote")}
                    </Button>
                  )}
                  {canDelete && (
                    <Button
                      variant="quiet-danger"
                      onClick={() => setRemove(true)}
                    >
                      {t("common.remove")}
                    </Button>
                  )}
                </ActionMenu>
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
        title={t("files.removeChat")}
        close={() => setRemove(false)}
        dismissible={!action.pending}
      >
        <p>{t("files.removeBytes", { name: file.filename })}</p>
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
          {t("files.remove")}
        </Button>
      </Dialog>
    </li>
  );
}
