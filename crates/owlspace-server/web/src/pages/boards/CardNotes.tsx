import { codeLabel } from "../../i18n/labels";
import { InspectorCollection } from "./InspectorCollection";
import { formatDate } from "../../i18n/locale";
import { useLocale } from "../../i18n/provider";
import { useQueries, useQuery } from "@tanstack/react-query";
import { useRef, useState, type DragEvent, type ReactNode } from "react";
import { Link } from "react-router";
import {
  checksum,
  downloadAttachment,
  removeAttachment,
  uploadAttachmentBytes,
} from "../../api/attachments";
import {
  checkRevision,
  RevisionConflict,
  type CardSnapshot,
  type People,
} from "../../api/boards";
import { downloadVersion, spaceFilesApi } from "../../api/files";
import { SpaceVersionFacts } from "../files/SpaceFilesTab";
import { channelsOptions, isDm } from "../../api/discussions";
import { api, required, type Schema } from "../../api/session";
import {
  accessLost,
  cardApi,
  readable,
  workspaceKey,
  type Scope,
} from "../../api/workspace";
import { formatBytes } from "../../api/format";
import {
  AgentBadge,
  Composer,
  InlineFileTrigger,
  MentionPicker,
  Button,
  Dialog,
  ErrorState,
  Field,
  Input,
  Textarea,
} from "../../components/ui";
import { SafeMarkdown } from "../../components/SafeMarkdown";
import { useAction } from "../../components/ui/action";

export { SafeMarkdown } from "../../components/SafeMarkdown";

type Comment = Schema<"Comment">;
const commentsApi = `${cardApi}/comments` as const;
const intentApi = `${commentsApi}/upload-intents` as const;

export function RevisionEditor({
  label,
  value,
  revision,
  multiline,
  save,
  reload,
  render,
  actions,
  inline = false,
  surfaceEdit = false,
}: {
  label: string;
  value: string;
  revision: number;
  multiline?: boolean;
  save: (_text: string, _revision: number) => Promise<void>;
  reload: () => Promise<unknown>;
  render: (_text: string) => ReactNode;
  actions?: ReactNode;
  inline?: boolean;
  surfaceEdit?: boolean;
}) {
  const { t } = useLocale();
  const [draft, setDraft] = useState<{
    text: string;
    base: number;
    compare: boolean;
  } | null>(null);
  const action = useAction();
  const conflict =
    action.error instanceof RevisionConflict ? action.error : null;
  function commit(expected: number) {
    if (!draft) return;
    void action.run(async () => {
      try {
        await save(draft.text, expected);
        setDraft(null);
      } catch (error) {
        if (error instanceof RevisionConflict || accessLost(error))
          await reload();
        throw error;
      }
    });
  }
  const begin = () => setDraft({ text: value, base: revision, compare: false });
  if (!draft && surfaceEdit)
    return (
      <div
        className="inspector-edit-description"
        onClick={(event) => {
          if (
            event.target instanceof Element &&
            !event.target.closest("a,button,input") &&
            !window.getSelection()?.toString()
          )
            begin();
        }}
      >
        {render(value)}
        <button
          className="sr-only inspector-description-key"
          type="button"
          onClick={begin}
        >
          {t("common.editNamed", { name: label })}
        </button>
      </div>
    );
  if (!draft && inline)
    return (
      <h2>
        <button
          type="button"
          className="inspector-edit-title"
          onClick={() =>
            setDraft({ text: value, base: revision, compare: false })
          }
        >
          {value}
        </button>
      </h2>
    );
  if (!draft) {
    const edit = (
      <Button
        variant={actions ? "secondary" : "quiet"}
        size={actions ? "sm" : "md"}
        onClick={() =>
          setDraft({ text: value, base: revision, compare: false })
        }
      >
        {t("automationEntry.edit")} {label}
      </Button>
    );
    return (
      <div className="revision-read">
        {render(value)}
        {actions ? (
          <div className="inspector-actions">
            {edit}
            {actions}
          </div>
        ) : (
          edit
        )}
      </div>
    );
  }
  const common = {
    autoFocus: true,
    value: draft.text,
    onChange: (
      event: React.ChangeEvent<HTMLInputElement | HTMLTextAreaElement>,
    ) => setDraft({ ...draft, text: event.currentTarget.value }),
  };
  return (
    <form
      className="product-form revision-editor"
      onKeyDown={(event) => {
        if (
          event.key !== "Escape" ||
          action.pending ||
          event.nativeEvent.isComposing
        )
          return;
        event.preventDefault();
        event.stopPropagation();
        setDraft(null);
      }}
      onSubmit={(event) => {
        event.preventDefault();
        commit(draft.base);
      }}
    >
      <Field label={t("common.editNamed", { name: label })}>
        {multiline ? (
          <Textarea {...common} rows={5} />
        ) : (
          <Input {...common} required maxLength={256} />
        )}
      </Field>
      {conflict ? (
        <div className="product-conflict" role="status">
          <strong>{t("card.fieldConflict", { field: label })}</strong>
          <p>
            {t("card.fieldConflictDetail", {
              current: conflict.current ?? revision,
              base: draft.base,
            })}
          </p>
          {conflict.detail && <p>{conflict.detail}</p>}
          {draft.compare && (
            <div className="revision-current">
              <small>{t("cardNotes.currentServerVersion")}</small>
              {render(value)}
            </div>
          )}
          <div className="product-actions">
            <Button
              type="button"
              onClick={() => {
                setDraft({ ...draft, compare: true });
                void reload();
              }}
            >
              {t("settingsForm.reloadCompare")}
            </Button>
            <Button
              type="button"
              disabled={
                action.pending ||
                revision === draft.base ||
                (conflict.current != null && revision < conflict.current)
              }
              onClick={() => commit(revision)}
            >
              {t("card.retryEdit", { revision: conflict.current ?? revision })}
            </Button>
          </div>
        </div>
      ) : (
        <ErrorState error={action.error} />
      )}
      <div className="product-actions">
        {!conflict && (
          <Button
            variant="primary"
            type="submit"
            disabled={action.pending || draft.text === value}
          >
            {t("cardNotes.save")} {label}
          </Button>
        )}
        <Button
          variant="quiet"
          disabled={action.pending}
          onClick={() => setDraft(null)}
        >
          {t("cardNotes.cancelEdit")}
        </Button>
      </div>
    </form>
  );
}

function agentMentions(body: string, agents: People["agents"]) {
  return agents
    .filter(({ name }) => body.includes(`@${name}`))
    .map(({ agent_id }) => agent_id);
}

async function writeComment(
  path: Scope & { card: string },
  body: Schema<"WriteComment">,
  key: string,
  comment?: string,
) {
  const header = { "Idempotency-Key": key };
  const result = comment
    ? await api.PATCH(`${commentsApi}/{comment}`, {
        params: { path: { ...path, comment }, header },
        body,
      })
    : await api.POST(commentsApi, { params: { path, header }, body });
  checkRevision(result);
}

async function attachFile(
  path: Scope & { card: string },
  revision: number,
  file: File,
  comment?: Pick<Schema<"WriteComment">, "body" | "mentioned_agent_ids">,
) {
  const key = crypto.randomUUID();
  const result = await api.POST(intentApi, {
    params: { path, header: { "Idempotency-Key": key } },
    body: {
      expected_revision: revision,
      content_type: file.type || "application/octet-stream",
      declared_size_bytes: file.size,
      sha256: await checksum(file),
      operation_id: key,
    },
  });
  checkRevision(result);
  const intent = required(result);
  try {
    await uploadAttachmentBytes(
      file,
      intent.upload,
      async () =>
        (
          await api.PUT(`${intentApi}/{intent}/content`, {
            params: { path: { ...path, intent: intent.intent_id } },
            headers: { "Content-Type": "application/octet-stream" },
            body: "",
            bodySerializer: () => file,
          })
        ).response,
    );
    await writeComment(
      path,
      {
        expected_revision: revision,
        body: comment?.body ?? "",
        ...(comment?.mentioned_agent_ids
          ? { mentioned_agent_ids: comment.mentioned_agent_ids }
          : {}),
        upload_intent_ids: [intent.intent_id],
        filenames: { [intent.intent_id]: file.name },
      },
      key,
    );
  } catch (error) {
    await api
      .DELETE(`${intentApi}/{intent}`, {
        params: { path: { ...path, intent: intent.intent_id } },
      })
      .catch(() => {});
    throw error;
  }
}

function useSingleFileDrop(enabled: boolean, accept: (_file: File) => void) {
  const [active, setActive] = useState(false);
  const [tooMany, setTooMany] = useState(false);
  const isFile = (event: DragEvent) =>
    event.dataTransfer.types.includes("Files");
  return {
    active,
    tooMany,
    handlers: {
      onDragOver(event: DragEvent) {
        if (!enabled || !isFile(event)) return;
        event.stopPropagation();
        event.preventDefault();
        event.dataTransfer.dropEffect = "copy";
        setActive(true);
      },
      onDragLeave(event: DragEvent) {
        if (
          !(event.relatedTarget instanceof Node) ||
          !event.currentTarget.contains(event.relatedTarget)
        )
          setActive(false);
      },
      onDrop(event: DragEvent) {
        if (!enabled || !isFile(event)) return;
        event.preventDefault();
        event.stopPropagation();
        setActive(false);
        const files = Array.from(event.dataTransfer.files);
        setTooMany(files.length > 1);
        if (files.length === 1 && files[0]) accept(files[0]);
      },
    },
  };
}

export function CommentComposer({
  card,
  path,
  people,
  refresh,
}: {
  card: CardSnapshot;
  path: Scope & { card: string };
  people: People;
  refresh: () => Promise<unknown>;
}) {
  const { locale, t } = useLocale();
  const [body, setBody] = useState("");
  const [file, setFile] = useState<File>();
  const [base, setBase] = useState(card.revision);
  const action = useAction();
  const field = useRef<HTMLTextAreaElement>(null);
  function post(expected: number) {
    if (!body.trim() && !file) return;
    void action.run(async () => {
      try {
        const content = {
          body,
          mentioned_agent_ids: agentMentions(body, people.agents),
        };
        if (file) await attachFile(path, expected, file, content);
        else
          await writeComment(
            path,
            { expected_revision: expected, ...content },
            crypto.randomUUID(),
          );
        setBody("");
        setFile(undefined);
        await refresh();
      } catch (error) {
        if (error instanceof RevisionConflict || accessLost(error))
          await refresh();
        throw error;
      }
    });
  }
  const conflict = action.error instanceof RevisionConflict;
  const mentions = [
    ...people.agents.map((agent) => ({
      value: agent.agent_id,
      label: agent.name,
      description: t("discussions.agent"),
      icon: <AgentBadge name={agent.name} status={agent.presence} />,
    })),
  ];
  function edit(next: string) {
    if (!body && !file) setBase(card.revision);
    setBody(next);
  }
  function stage(next: File) {
    if (!body && !file) setBase(card.revision);
    setFile(next);
  }
  const drop = useSingleFileDrop(!action.pending, stage);
  return (
    <div
      className="comment-drop"
      data-active={drop.active || undefined}
      data-draft={Boolean(body || file || action.error) || undefined}
      {...drop.handlers}
    >
      {drop.active && (
        <span className="inspector-drop-hint" role="status">
          {t("cardInspector.dropComment")}
        </span>
      )}
      {drop.tooMany && (
        <small role="status">{t("cardInspector.singleFile")}</small>
      )}
      <Composer
        label={t("cardNotes.writeAComment")}
        textarea={{
          ref: field,
          value: body,
          disabled: action.pending,
          placeholder: t("cardNotes.shareAnUpdateOrHandoff"),
          onChange: ({ currentTarget }) => edit(currentTarget.value),
          onKeyDown: (event) => {
            if (
              event.key !== "Enter" ||
              !(event.metaKey || event.ctrlKey) ||
              event.nativeEvent.isComposing ||
              event.keyCode === 229
            )
              return;
            event.preventDefault();
            if (!conflict && !action.pending) post(base);
          },
        }}
        onSubmit={() => {
          if (!conflict) post(base);
        }}
        submit={action.pending ? t("card.posting") : t("card.postComment")}
        submitDisabled={conflict || (!file && !body.trim())}
        busy={action.pending}
        tools={
          <>
            <InlineFileTrigger
              multiple={false}
              disabled={action.pending}
              onFiles={([next]) => {
                if (next) stage(next);
              }}
              attachments={
                file
                  ? [
                      {
                        key: file.name,
                        name: file.name,
                        detail: formatBytes(file.size, locale),
                        remove: () => setFile(undefined),
                      },
                    ]
                  : []
              }
            />
            <MentionPicker
              options={mentions}
              disabled={action.pending}
              choose={(id) => {
                const next = mentions.find((item) => item.value === id);
                if (!next) return;
                edit(
                  `${body}${body && !/\s$/u.test(body) ? " " : ""}@${next.label} `,
                );
                field.current?.focus();
              }}
            />
          </>
        }
      >
        {conflict ? (
          <div className="product-conflict" role="status">
            <p>{t("card.commentConflict", { revision: base })}</p>
            <Button onClick={() => void refresh()}>
              {t("settingsForm.reloadCompare")}
            </Button>
            <Button
              disabled={action.pending || card.revision === base}
              onClick={() => post(card.revision)}
            >
              {t("card.retryComment", { revision: card.revision })}
            </Button>
          </div>
        ) : (
          <ErrorState error={action.error} />
        )}
      </Composer>
    </div>
  );
}

function CommentItem({
  comment,
  own,
  path,
  people,
  cardLink,
  refresh,
}: {
  comment: Comment;
  own: boolean;
  path: Scope & { card: string };
  people: People;
  cardLink: (_id: string) => string;
  refresh: () => Promise<unknown>;
}) {
  const { locale, t } = useLocale();
  const action = useAction();
  const author =
    people.roster.find(
      ({ account_id }) => account_id === comment.author_account_id,
    )?.display_name ??
    people.agents.find(
      ({ agent_id }) => agent_id === comment.author_principal_id,
    )?.name ??
    t("card.workspaceContributor");
  const render = (text: string) => (
    <SafeMarkdown
      body={text}
      linked={comment.linked_cards}
      cardLink={cardLink}
    />
  );
  return (
    <article className="card-comment">
      <header>
        <strong>{author}</strong>
        <time dateTime={comment.created_at}>
          {formatDate(locale, comment.created_at)}
        </time>
        {comment.edited_at && <small>{t("cardNotes.edited")}</small>}
      </header>
      {comment.deleted_at ? (
        <p className="muted">{t("cardNotes.commentDeleted")}</p>
      ) : own ? (
        <>
          <RevisionEditor
            label={t("cardNotes.comment")}
            multiline
            value={comment.body}
            revision={comment.revision}
            render={render}
            reload={refresh}
            save={async (body, expected_revision) => {
              await writeComment(
                path,
                {
                  body,
                  expected_revision,
                  mentioned_agent_ids: agentMentions(body, people.agents),
                },
                crypto.randomUUID(),
                comment.id,
              );
              await refresh();
            }}
          />
          <details className="comment-delete">
            <summary>{t("cardNotes.deleteComment")}</summary>
            <Button
              variant="danger"
              disabled={action.pending}
              onClick={() =>
                void action.run(async () => {
                  checkRevision(
                    await api.DELETE(`${commentsApi}/{comment}`, {
                      params: {
                        path: { ...path, comment: comment.id },
                        query: { expected_revision: comment.revision },
                      },
                    }),
                  );
                  await refresh();
                })
              }
            >
              {t("cardNotes.confirmDelete")}
            </Button>
          </details>
          <ErrorState error={action.error} />
        </>
      ) : (
        render(comment.body)
      )}
    </article>
  );
}

export function useCardComments(scope: Scope, id: string) {
  return useQuery({
    queryKey: workspaceKey(scope, "cards", id, "comments"),
    queryFn: async ({ signal }) =>
      required(
        await api.GET(commentsApi, {
          params: { path: { ...scope, card: id } },
          signal,
        }),
      ),
  });
}

function PinnedVersion({
  scope,
  artifact,
  close,
}: {
  scope: Scope;
  artifact: Schema<"Artifact"> & {
    target: Extract<Schema<"ArtifactTarget">, { kind: "space_file" }>;
  };
  close: () => void;
}) {
  const { t } = useLocale();
  const { path_id, version_id } = artifact.target;
  const version = useQuery({
    queryKey: workspaceKey(scope, "files", "version", path_id, version_id),
    queryFn: async ({ signal }) =>
      required(
        await api.GET(`${spaceFilesApi}/{path_id}/versions/{version_id}`, {
          params: { path: { ...scope, path_id, version_id } },
          signal,
        }),
      ),
  });
  const action = useAction();
  const data = readable(version);
  return (
    <Dialog open title={artifact.title} close={close}>
      <p className="meta">{t("cardNotes.pinnedSpaceFileVersion")}</p>
      {version.isPending && <p>{t("cardNotes.loadingVersion")}</p>}
      {data && (
        <>
          <SpaceVersionFacts version={data} />
          <Button
            disabled={action.pending}
            onClick={() =>
              void action.run(() => downloadVersion(scope, path_id, version_id))
            }
          >
            {t("cardNotes.downloadPinnedVersion")}
          </Button>
        </>
      )}
      <ErrorState error={version.error ?? action.error} />
    </Dialog>
  );
}

export function CardAttachments({
  scope,
  card,
  comments,
  writable,
  account,
  refresh,
  children,
}: {
  scope: Scope;
  card: CardSnapshot;
  comments: Comment[];
  writable: boolean;
  account: string;
  refresh: () => Promise<unknown>;
  children: ReactNode;
}) {
  const { t } = useLocale();
  const path = { ...scope, card: card.id };
  const action = useAction();
  const artifacts = useQuery({
    queryKey: workspaceKey(scope, "cards", card.id, "artifacts"),
    queryFn: async ({ signal }) =>
      required(
        await api.GET(`${cardApi}/artifacts`, { params: { path }, signal }),
      ),
  });
  const pins = (readable(artifacts) ?? []).flatMap((artifact) =>
    artifact.target.kind === "space_file"
      ? [{ ...artifact, target: artifact.target }]
      : [],
  );
  const [pin, setPin] = useState<string>();
  const selected = pins.find(({ id }) => id === pin);
  const attachments = useQueries({
    queries: comments
      .filter((entry) => !entry.deleted_at)
      .map((comment) => ({
        queryKey: workspaceKey(
          scope,
          "cards",
          card.id,
          "attachments",
          comment.id,
        ),
        queryFn: async ({ signal }: { signal: AbortSignal }) =>
          required(
            await api.GET(`${commentsApi}/{comment}/attachments`, {
              params: { path: { ...path, comment: comment.id } },
              signal,
            }),
          ),
      })),
  });
  const all = attachments.flatMap((query) => readable(query) ?? []);
  function attach(file: File) {
    void action.run(async () => {
      await attachFile(path, card.revision, file);
      await refresh();
    });
  }
  const drop = useSingleFileDrop(writable && !action.pending, attach);
  return (
    <div
      className="inspector-body-drop"
      data-active={drop.active || undefined}
      {...drop.handlers}
    >
      {drop.active && (
        <span className="inspector-drop-hint" role="status">
          {t("cardInspector.dropCard")}
        </span>
      )}
      {children}
      <section className="inspector-attachments">
        {Boolean(pins.length || all.length) && (
          <h3>{t("cardNotes.attachments")}</h3>
        )}
        {!!pins.length && (
          <ul
            aria-label={t("cardNotes.pinnedSpaceFiles")}
            className="inspector-list"
          >
            {pins.map((item) => (
              <li key={item.id}>
                <Button variant="quiet" onClick={() => setPin(item.id)}>
                  {item.title}
                </Button>
                <span className="meta">{t("cardNotes.pinnedVersion")}</span>
              </li>
            ))}
          </ul>
        )}
        {selected && (
          <PinnedVersion
            key={selected.id}
            scope={scope}
            artifact={selected}
            close={() => setPin(undefined)}
          />
        )}
        <ErrorState error={artifacts.error} />
        {!!all.length && (
          <ul className="inspector-list">
            {all.map((attachment) => (
              <li key={attachment.id}>
                <Button
                  variant="quiet"
                  disabled={!attachment.available || action.pending}
                  onClick={() =>
                    void action.run(() =>
                      downloadAttachment(scope, attachment.id),
                    )
                  }
                >
                  {attachment.filename}
                </Button>
                {!attachment.available && (
                  <span className="muted">{t("files.unavailable")}</span>
                )}
                {writable &&
                  attachment.owner_kind === "card_comment" &&
                  comments.some(
                    (entry) =>
                      entry.id === attachment.comment_id &&
                      entry.author_account_id === account,
                  ) && (
                    <Button
                      variant="quiet"
                      disabled={action.pending}
                      aria-label={t("common.removeNamed", {
                        name: attachment.filename,
                      })}
                      onClick={() =>
                        void action.run(async () => {
                          await removeAttachment(
                            scope,
                            attachment.id,
                            attachment.comment_revision,
                          );
                          await refresh();
                        })
                      }
                    >
                      {t("common.remove")}
                    </Button>
                  )}
              </li>
            ))}
          </ul>
        )}
        {writable && (
          <InlineFileTrigger
            label={t("cardNotes.attachAFile")}
            text={t("cardInspector.attach")}
            multiple={false}
            disabled={action.pending}
            onFiles={([file]) => {
              if (file) attach(file);
            }}
          />
        )}
        {drop.tooMany && (
          <small role="status">{t("cardInspector.singleFile")}</small>
        )}
        <ErrorState
          error={
            action.error ?? attachments.find((query) => query.error)?.error
          }
        />
      </section>
    </div>
  );
}

export function CardDiscussion({
  scope,
  card,
  comments,
  writable,
  account,
  people,
  cardLink,
  refresh,
}: {
  scope: Scope;
  card: CardSnapshot;
  comments: ReturnType<typeof useCardComments>;
  writable: boolean;
  account: string;
  people: People;
  cardLink: (_id: string) => string;
  refresh: () => Promise<unknown>;
}) {
  const { t } = useLocale();
  const path = { ...scope, card: card.id };
  const channels = useQuery({
    ...channelsOptions(scope),
    enabled: card.linked_discussions.length > 0,
  });
  const entries = readable(comments) ?? [];
  const [showActivity, setShowActivity] = useState(false);
  const activity = useQuery({
    queryKey: workspaceKey(scope, "cards", card.id, "activity"),
    enabled: showActivity,
    queryFn: async ({ signal }) =>
      required(
        await api.GET(`${cardApi}/activity`, { params: { path }, signal }),
      ),
  });
  const timeline = [
    ...entries.map((entry) => ({ comment: true as const, entry })),
    ...(showActivity
      ? (readable(activity) ?? []).map((entry) => ({
          comment: false as const,
          entry,
        }))
      : []),
  ].sort((a, b) => a.entry.created_at.localeCompare(b.entry.created_at));
  return (
    <>
      <InspectorCollection
        title={t("card.discussions")}
        count={card.linked_discussions.length + card.linked_comments.length}
      >
        {card.linked_discussions.map((discussion) => {
          const channel = readable(channels)?.find(
            ({ id }) => id === discussion.channel_id,
          );
          const title = discussion.channel_name
            ? `#${discussion.channel_name}`
            : t("chat.directMessage");
          const to =
            channel &&
            `${cardLink(card.id).replace(/\/cards\/[^/]+$/, "")}/${isDm(channel.kind) ? "dms" : "channels"}/${channel.id}?message=${discussion.message_id}`;
          return (
            <article className="discussion-summary" key={discussion.message_id}>
              {to ? <Link to={to}>{title}</Link> : <strong>{title}</strong>}
              {discussion.created_from_message && (
                <span className="meta-pill">{t("cardNotes.source")}</span>
              )}
              <p>{discussion.snippet}</p>
            </article>
          );
        })}
        {card.linked_comments.map((link) => (
          <Link
            className="inline-card-link"
            key={link.comment_id}
            to={cardLink(link.card_id)}
          >
            {t("cardNotes.relatedCardComment")}
          </Link>
        ))}
      </InspectorCollection>
      <section className="inspector-section">
        <div className="row spread">
          <h3>{t("cardNotes.comments")}</h3>
          <Button
            variant="quiet"
            size="sm"
            aria-expanded={showActivity}
            onClick={() => setShowActivity(!showActivity)}
          >
            {t("cardNotes.activity")}
          </Button>
        </div>
        <ErrorState
          error={comments.error ?? (showActivity ? activity.error : undefined)}
        />
        {!timeline.length && !comments.isPending && !comments.error && (
          <p className="muted">{t("cardNotes.noCommentsYet")}</p>
        )}
        <ol className="inspector-timeline">
          {timeline.map(({ comment, entry }) => (
            <li key={`${comment}:${entry.id}`}>
              {comment ? (
                <CommentItem
                  comment={entry}
                  own={writable && entry.author_account_id === account}
                  path={path}
                  people={people}
                  cardLink={cardLink}
                  refresh={refresh}
                />
              ) : (
                <ActivityEntry event={entry} people={people} />
              )}
            </li>
          ))}
        </ol>
      </section>
    </>
  );
}

function ActivityEntry({
  event,
  people,
}: {
  event: Schema<"CardActivity">;
  people: People;
}) {
  const { t, locale } = useLocale();
  const name =
    people.roster.find(
      ({ account_id }) => account_id === event.actor_account_id,
    )?.display_name ??
    people.agents.find(({ agent_id }) => agent_id === event.actor_principal_id)
      ?.name ??
    codeLabel(t, event.principal_kind);
  const summary = event.summary;
  const note =
    typeof summary === "object" && summary
      ? "resolution_note" in summary
        ? summary.resolution_note
        : "note" in summary
          ? summary.note
          : null
      : null;
  return (
    <div className="card-activity-entry">
      <strong>{codeLabel(t, event.operation)}</strong>
      <small>
        {name} ·{" "}
        <time dateTime={event.created_at}>
          {formatDate(locale, event.created_at)}
        </time>
      </small>
      {typeof note === "string" && note && <SafeMarkdown body={note} />}
    </div>
  );
}
