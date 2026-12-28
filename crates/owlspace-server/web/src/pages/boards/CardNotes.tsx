import {
  useComposerMentions,
  type MentionChoice,
} from "../../components/ui/ComposerMentions";
import type { MentionAnchor } from "../../components/ui/mention-text";
import { agentRuntimeIcon } from "../fleet/Runtime";
import type { ReturnContext } from "./cardNavigation";
import {
  discussionAuthor,
  mentionFields,
  mentionKey,
  mentionRefs,
  type MentionRef,
} from "../../api/discussion-identity";
import { ActionMenu } from "../../components/ui/ActionMenu";
import { ConfirmAction } from "../../components/ui/Operations";
import { AgentLabel } from "../../components/AgentLabel";
import { MentionDeliveries } from "../../components/MentionDelivery";
import { discussionDetailKey } from "../../api/discussion-projection";
import {
  uploadCardComment,
  writeComment,
} from "../../api/card-comment-uploads";
import type { useCardCommentUploads } from "./useCardCommentUploads";
import {
  cardCommentApi as commentApi,
  cardCommentsOptions,
  commentAttachmentsOptions,
} from "../../api/discussion-queries";
import { codeLabel } from "../../i18n/labels";
import { InspectorCollection } from "./InspectorCollection";
import { formatDate } from "../../i18n/locale";
import { useLocale } from "../../i18n/provider";
import { useInfiniteQuery, useQueries, useQuery } from "@tanstack/react-query";
import {
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  type DragEvent,
  type ReactNode,
} from "react";
import { Link, useLocation } from "react-router";
import {
  attachmentUsageOptions,
  downloadAttachment,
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
import {
  appendCommentFiles,
  commentAttachmentCap,
} from "../../api/comment-attachments";
import {
  cardTitleLimit,
  commentBodyLimit,
  scalarCount,
  utf8Size,
} from "../../api/text-limits";
import { useAttachmentRemoval } from "../../components/AttachmentRemoval";
import {
  DiscussionBodyActions,
  DiscussionCopyButton,
  useDiscussionBody,
} from "../../components/DiscussionBodyActions";
import {
  api,
  required,
  useScopeGeneration,
  useCapabilities,
  type Schema,
} from "../../api/session";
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
  Avatar,
  Icon,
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
import {
  useNavigationDraft,
  useNavigationLock,
} from "../../components/ui/navigation-lock";

export { SafeMarkdown } from "../../components/SafeMarkdown";

type Comment = Schema<"Comment">;
type CommentUploads = ReturnType<typeof useCardCommentUploads>;
type CommentSummary = Schema<"CommentSummary">;

export function RevisionEditor({
  label,
  value,
  revision,
  multiline,
  save,
  reload,
  render,
  renderHeader,
  inline = false,
  surfaceEdit = false,
  commentBody = false,
  ready = true,
  mentionEditor,
}: {
  label: string;
  value: string;
  revision: number;
  multiline?: boolean;
  save: (
    _text: string,
    _revision: number,
    _mentions: MentionRef[],
  ) => Promise<void>;
  reload: () => Promise<unknown>;
  render: (_text: string) => ReactNode;
  renderHeader?: (_begin?: () => void) => ReactNode;
  inline?: boolean;
  surfaceEdit?: boolean;
  commentBody?: boolean;
  ready?: boolean;
  mentionEditor?: { people: People; account: string; initial: MentionRef[] };
}) {
  const { t } = useLocale();
  const [draft, setDraft] = useState<{
    text: string;
    base: number;
    compare: boolean;
    mentions: MentionRef[];
  } | null>(null);
  const action = useAction();
  useNavigationLock(action.pending);
  useNavigationDraft(
    !!draft &&
      (draft.text !== value ||
        draft.mentions.map(mentionKey).join() !==
          (mentionEditor?.initial ?? []).map(mentionKey).join()),
  );
  const conflict =
    action.error instanceof RevisionConflict ? action.error : null;
  const invalid =
    draft &&
    (commentBody
      ? utf8Size(draft.text) > commentBodyLimit
      : !multiline && scalarCount(draft.text) > cardTitleLimit);
  function commit(expected: number) {
    if (!draft || invalid || !ready) return;
    void action.run(async () => {
      try {
        await save(draft.text, expected, draft.mentions);
        setDraft(null);
      } catch (error) {
        if (error instanceof RevisionConflict || accessLost(error))
          await reload();
        throw error;
      }
    });
  }
  const begin = () =>
    setDraft({
      text: value,
      base: revision,
      compare: false,
      mentions: mentionEditor?.initial ?? [],
    });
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
            setDraft({
              text: value,
              base: revision,
              compare: false,
              mentions: mentionEditor?.initial ?? [],
            })
          }
        >
          {value}
        </button>
      </h2>
    );
  if (!draft)
    return (
      <>
        {renderHeader?.(begin)}
        {render(value)}
      </>
    );
  const common = {
    autoFocus: true,
    value: draft.text,
    onChange: (
      event: React.ChangeEvent<HTMLInputElement | HTMLTextAreaElement>,
    ) => setDraft({ ...draft, text: event.currentTarget.value }),
  };
  return (
    <>
      {renderHeader?.()}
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
        <Field
          label={t("common.editNamed", { name: label })}
          hint={
            invalid &&
            t(commentBody ? "cardNotes.bodyLimit" : "card.titleLimit")
          }
        >
          {multiline ? (
            <Textarea {...common} rows={5} aria-invalid={!!invalid} />
          ) : (
            <Input {...common} required aria-invalid={!!invalid} />
          )}
        </Field>
        {mentionEditor && (
          <CommentMentions
            {...mentionEditor}
            selected={draft.mentions}
            disabled={action.pending}
            change={(mentions, added) =>
              setDraft({
                ...draft,
                mentions,
                text: added ? appendMention(draft.text, added) : draft.text,
              })
            }
          />
        )}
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
            {draft.compare && ready && (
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
                  !!invalid ||
                  !ready ||
                  revision === draft.base ||
                  (conflict.current != null && revision < conflict.current)
                }
                onClick={() => commit(revision)}
              >
                {t("card.retryEdit", {
                  revision: conflict.current ?? revision,
                })}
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
              disabled={
                action.pending ||
                !!invalid ||
                !ready ||
                (draft.text === value &&
                  (!mentionEditor ||
                    draft.mentions.map(mentionKey).join() ===
                      mentionEditor.initial.map(mentionKey).join()))
              }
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
    </>
  );
}

const appendMention = (body: string, name: string) =>
  `${body}${body && !/\s$/u.test(body) ? " " : ""}@${name} `;

function CommentMentions({
  people,
  account,
  selected,
  change,
  disabled,
}: {
  people: People;
  account: string;
  selected: MentionRef[];
  change: (_next: MentionRef[], _added?: string) => void;
  disabled: boolean;
}) {
  const { t } = useLocale();
  const humans = people.roster.map((person) => ({
    kind: "human" as const,
    id: person.account_id,
    label: person.display_name,
    icon: <Avatar name={person.display_name} />,
  }));
  const agents = people.agents.map((agent) => ({
    kind: "agent" as const,
    id: agent.agent_id,
    label: agent.name,
    icon: <AgentBadge name={agent.name} status={agent.presence} />,
  }));
  const targets = [...humans, ...agents];
  const choices = targets.filter(
    (target) =>
      target.id !== account &&
      !selected.some((ref) => mentionKey(ref) === mentionKey(target)),
  );
  return (
    <div className="row collab-wrap">
      <MentionPicker
        disabled={disabled}
        options={choices.map((target) => ({
          value: mentionKey(target),
          label:
            target.kind === "agent"
              ? t("identity.agentName", { name: target.label })
              : target.label,
          presentation: <bdi>{target.label}</bdi>,
          icon: target.icon,
          description:
            target.kind === "agent" ? <AgentLabel /> : t("chat.authorMember"),
        }))}
        choose={(key) => {
          const target = choices.find(
            (candidate) => mentionKey(candidate) === key,
          );
          if (target)
            change(
              [...selected, { kind: target.kind, id: target.id }],
              target.label,
            );
        }}
      />
      {selected.length > 0 && (
        <div className="picker-chips" aria-label={t("chat.mentions")}>
          {selected.map((ref) => {
            const key = mentionKey(ref);
            const label =
              targets.find((target) => mentionKey(target) === key)?.label ??
              t(
                ref.kind === "agent"
                  ? "discussions.agent"
                  : "chat.authorMember",
              );
            return (
              <button
                className="picker-chip"
                key={key}
                type="button"
                disabled={disabled}
                aria-label={t("chat.removeMention", {
                  name:
                    ref.kind === "agent"
                      ? t("identity.agentName", { name: label })
                      : label,
                })}
                onClick={() =>
                  change(
                    selected.filter((target) => mentionKey(target) !== key),
                  )
                }
              >
                <span>
                  @<bdi>{label}</bdi>
                </span>
                {ref.kind === "agent" && <AgentLabel />}
                <Icon name="close" />
              </button>
            );
          })}
        </div>
      )}
    </div>
  );
}

function useCommentAttachmentCap(scope: Scope) {
  const enabled = useCapabilities(true).data?.space_files_enabled === true;
  const usage = useQuery({ ...attachmentUsageOptions(scope), enabled });
  return { enabled, cap: commentAttachmentCap(readable(usage)?.chat_files) };
}

function useCommentFileDrop(
  enabled: boolean,
  accept: (_files: File[]) => void,
) {
  const [active, setActive] = useState(false);
  const isFile = (event: DragEvent) =>
    event.dataTransfer.types.includes("Files");
  return {
    active,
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
        if (files.length) accept(files);
      },
    },
  };
}

export function CommentComposer({
  card,
  path,
  account,
  uploads,
  people,
  refresh,
}: {
  card: CardSnapshot;
  path: Scope & { card: string };
  account: string;
  uploads: CommentUploads;
  people: People;
  refresh: () => Promise<unknown>;
}) {
  const { locale, t } = useLocale();
  const [body, setBody] = useState("");
  const [files, setFiles] = useState<File[]>([]);
  const [tooManyFiles, setTooManyFiles] = useState(false);
  const [mentions, setMentions] = useState<MentionAnchor[]>([]);
  const { cap, enabled } = useCommentAttachmentCap(path);
  const bodyTooLong = utf8Size(body) > commentBodyLimit;
  const canPost =
    !bodyTooLong && files.length <= cap && (!!body.trim() || !!files.length);
  const [base, setBase] = useState(card.revision);
  const action = useAction();
  const pending = action.pending || uploads.busy;
  useNavigationLock(pending);
  useNavigationDraft(!!body.trim() || files.length > 0);
  const field = useRef<HTMLTextAreaElement>(null);
  function post(expected: number) {
    if (!canPost || pending) return;
    const submit = async (signal?: AbortSignal) => {
      try {
        const content = {
          body,
          ...mentionFields(mentions),
        };
        if (signal)
          await uploadCardComment(
            path,
            account,
            expected,
            files,
            signal,
            content,
          );
        else
          await writeComment(
            path,
            { expected_revision: expected, ...content },
            crypto.randomUUID(),
          );
        if (signal?.aborted) return;
        setBody("");
        setMentions([]);
        setFiles([]);
        setTooManyFiles(false);
        await refresh();
      } catch (error) {
        if (
          !signal?.aborted &&
          (error instanceof RevisionConflict || accessLost(error))
        )
          await refresh();
        throw error;
      }
    };
    void action.run(() => (files.length ? uploads.run(submit) : submit()));
  }
  const conflict = action.error instanceof RevisionConflict;
  function edit(next: string) {
    if (!body && !files.length) setBase(card.revision);
    setBody(next);
  }
  const choices: MentionChoice[] = [
    ...people.roster
      .filter(({ account_id }) => account_id !== account)
      .map((person): MentionChoice => ({
        kind: "human",
        id: person.account_id,
        label: person.display_name,
        icon: <Avatar name={person.display_name} src={person.avatar_url} />,
      })),
    ...people.agents.map((agent): MentionChoice => ({
      kind: "agent",
      id: agent.agent_id,
      label: agent.name,
      icon: (
        <AgentBadge
          name={agent.name}
          status={agent.presence}
          {...agentRuntimeIcon(agent.observed_runtime_state?.effective.harness)}
        />
      ),
    })),
  ];
  const mention = useComposerMentions({
    field,
    value: body,
    change: edit,
    selected: mentions,
    select: setMentions,
    choices,
    disabled: pending,
  });
  function stage(next: File[]) {
    if (pending || !next.length) return;
    const staged = appendCommentFiles(files, next, cap);
    setTooManyFiles(!staged);
    if (!staged) return;
    if (!body && !files.length) setBase(card.revision);
    setFiles(staged);
  }
  const drop = useCommentFileDrop(enabled && !pending, stage);
  return (
    <div
      className="comment-drop"
      data-active={drop.active || undefined}
      data-draft={Boolean(body || files.length || action.error) || undefined}
      {...drop.handlers}
    >
      {drop.active && (
        <span className="inspector-drop-hint" role="status">
          {t("cardInspector.dropComment")}
        </span>
      )}
      {(tooManyFiles || files.length > cap) && (
        <small role="status">
          {t("cardNotes.attachmentLimit", { count: cap })}
        </small>
      )}
      <Composer
        label={t("cardNotes.writeAComment")}
        mentionPopup={mention.popup}
        textarea={{
          ref: field,
          value: body,
          disabled: pending,
          "aria-invalid": bodyTooLong,
          placeholder: t("cardNotes.shareAnUpdateOrHandoff"),
          ...mention.textarea,
          onKeyDown: (event) => {
            if (mention.onKeyDown(event)) return;
            if (
              event.key !== "Enter" ||
              !(event.metaKey || event.ctrlKey) ||
              event.nativeEvent.isComposing ||
              event.keyCode === 229
            )
              return;
            event.preventDefault();
            if (!conflict && !pending) post(base);
          },
        }}
        onSubmit={() => {
          mention.close();
          if (!conflict) post(base);
        }}
        submit={action.pending ? t("card.posting") : t("card.postComment")}
        submitDisabled={pending || conflict || !canPost}
        busy={action.pending}
        tools={
          <>
            {enabled ? (
              <InlineFileTrigger
                multiple
                disabled={pending}
                onFiles={stage}
                attachments={files.map((file, index) => ({
                  key: `${index}:${file.name}`,
                  name: file.name,
                  detail: formatBytes(file.size, locale),
                  remove: () => {
                    setFiles(files.filter((_, position) => position !== index));
                    setTooManyFiles(false);
                  },
                }))}
              />
            ) : (
              <small className="muted">{t("files.notConfigured")}</small>
            )}
            {mention.button}
            {mention.chips}
          </>
        }
      >
        {bodyTooLong && <small role="status">{t("cardNotes.bodyLimit")}</small>}
        {conflict ? (
          <div className="product-conflict" role="status">
            <p>{t("card.commentConflict", { revision: base })}</p>
            <Button onClick={() => void refresh()}>
              {t("settingsForm.reloadCompare")}
            </Button>
            <Button
              disabled={pending || !canPost || card.revision === base}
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

export async function deleteCardComment(
  path: Scope & { card: string; comment: string },
  expectedRevision: number,
  dismiss: () => void,
  refresh: () => Promise<unknown>,
) {
  try {
    checkRevision(
      await api.DELETE(commentApi, {
        params: { path, query: { expected_revision: expectedRevision } },
      }),
    );
  } catch (error) {
    if (!(error instanceof RevisionConflict)) throw error;
    dismiss();
  }
  await refresh();
}

function CommentItem({
  comment: summary,
  account,
  writable,
  path,
  people,
  cardLink,
  boardReturn,
  refresh,
  refreshComments,
}: {
  comment: CommentSummary;
  account: string;
  writable: boolean;
  path: Scope & { card: string };
  people: People;
  cardLink: (_id: string) => string;
  boardReturn: ReturnContext | undefined;
  refresh: () => Promise<unknown>;
  refreshComments: () => Promise<unknown>;
}) {
  const { locale, t } = useLocale();
  const [deleting, setDeleting] = useState<{
    generation: number;
    revision: number;
  }>();
  const body = useDiscussionBody<Comment>({
    scope: path,
    domain: "cards",
    owner: path.card,
    summary,
    deleted: !!summary.deleted_at,
    fetchDetail: async (signal) =>
      required(
        await api.GET(commentApi, {
          params: {
            path: { ...path, comment: summary.id },
            query: { expected_revision: summary.revision },
          },
          signal,
          cache: "no-store",
        }),
      ),
    refresh: refreshComments,
  });
  const comment = body.value;
  const identity = discussionAuthor(comment, account);
  const own = writable && identity?.own;
  const currentDelete =
    own &&
    !comment.deleted_at &&
    !body.unavailable &&
    deleting?.generation === body.generation &&
    deleting.revision === comment.revision
      ? deleting
      : undefined;
  useLayoutEffect(() => {
    if (deleting && !currentDelete) setDeleting(undefined);
  }, [deleting, currentDelete]);
  const closeDelete = () =>
    setDeleting((snapshot) =>
      snapshot === currentDelete ? undefined : snapshot,
    );
  const author =
    identity?.kind === "human"
      ? (people.roster.find(({ account_id }) => account_id === identity.id)
          ?.display_name ?? t("chat.authorMember"))
      : (people.agents.find(({ agent_id }) => agent_id === identity?.id)
          ?.name ?? t("card.workspaceContributor"));
  const render = (text: string) => (
    <SafeMarkdown
      body={text}
      linked={comment.linked_cards}
      cardLink={cardLink}
      cardLinkState={boardReturn ? { boardReturn } : undefined}
    />
  );
  const header = (edit?: () => void, editing = false) => (
    <header>
      {identity?.kind === "agent" ? (
        <span aria-hidden="true">
          <AgentBadge name={author} status="unknown" />
        </span>
      ) : (
        <Avatar name={author} />
      )}
      <strong>
        <bdi>{author}</bdi>
      </strong>
      {identity?.kind === "agent" && <AgentLabel />}
      <time dateTime={comment.created_at}>
        {formatDate(locale, comment.created_at)}
      </time>
      {comment.edited_at && <small>{t("cardNotes.edited")}</small>}
      {!editing && !comment.deleted_at && !body.unavailable && (
        <div className="card-comment-actions">
          <ActionMenu label={t("common.moreActions")}>
            {edit && (
              <Button variant="quiet" disabled={!body.complete} onClick={edit}>
                {t("cardNotes.editComment")}
              </Button>
            )}
            <DiscussionCopyButton state={body} />
            {edit && (
              <Button
                variant="quiet-danger"
                disabled={!body.complete}
                onClick={() =>
                  setDeleting({
                    generation: body.generation,
                    revision: comment.revision,
                  })
                }
              >
                {t("cardNotes.deleteComment")}
              </Button>
            )}
          </ActionMenu>
        </div>
      )}
    </header>
  );
  return (
    <article className="card-comment">
      {(!own || comment.deleted_at || body.unavailable) && header()}
      {comment.deleted_at ? (
        <p className="muted">{t("cardNotes.commentDeleted")}</p>
      ) : body.unavailable ? (
        <DiscussionBodyActions state={body} bodyBytes={summary.body_bytes} />
      ) : (
        <>
          {own ? (
            <RevisionEditor
              key={body.generation}
              label={t("cardNotes.comment")}
              multiline
              commentBody
              ready={!!body.complete}
              value={comment.body}
              revision={comment.revision}
              render={render}
              renderHeader={(begin) => header(begin, !begin)}
              reload={refresh}
              mentionEditor={{ people, account, initial: mentionRefs(comment) }}
              save={async (body, expected_revision, mentions) => {
                await writeComment(
                  path,
                  {
                    body,
                    expected_revision,
                    ...mentionFields(mentions),
                  },
                  crypto.randomUUID(),
                  comment.id,
                );
                await refresh();
              }}
            />
          ) : (
            render(comment.body)
          )}
          <DiscussionBodyActions state={body} bodyBytes={summary.body_bytes} />
          <MentionDeliveries
            deliveries={comment.mention_deliveries}
            agents={people.agents}
          />
          {currentDelete && (
            <ConfirmAction
              title={t("cardNotes.deleteComment")}
              detail={t("cardNotes.deleteCommentDetail")}
              label={t("cardNotes.confirmDelete")}
              close={closeDelete}
              perform={() =>
                deleteCardComment(
                  { ...path, comment: comment.id },
                  currentDelete.revision,
                  closeDelete,
                  refresh,
                )
              }
            />
          )}
        </>
      )}
    </article>
  );
}

export function useCardComments(scope: Scope, id: string) {
  return useInfiniteQuery(
    cardCommentsOptions({ ...scope, card: id }, useScopeGeneration(scope)),
  );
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
  uploads,
  refresh,
  children,
}: {
  scope: Scope;
  card: CardSnapshot;
  comments: CommentSummary[];
  writable: boolean;
  account: string;
  uploads: CommentUploads;
  refresh: () => Promise<unknown>;
  children: ReactNode;
}) {
  const { t } = useLocale();
  const path = { ...scope, card: card.id };
  const action = useAction();
  const { cap, enabled } = useCommentAttachmentCap(scope);
  const [tooManyFiles, setTooManyFiles] = useState(false);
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
  const generation = useScopeGeneration(scope);
  const attachments = useQueries({
    queries: (enabled ? comments : [])
      .filter((entry) => !entry.deleted_at)
      .map((comment) =>
        commentAttachmentsOptions({ ...path, comment: comment.id }, generation),
      ),
  });
  const all = attachments.flatMap((query) => readable(query) ?? []);
  function attach(files: File[]) {
    if (!files.length) return;
    setTooManyFiles(files.length > cap);
    if (files.length > cap) return;
    void action.run(() =>
      uploads.run(async (signal) => {
        try {
          await uploadCardComment(path, account, card.revision, files, signal);
        } finally {
          if (!signal.aborted) await refresh();
        }
      }),
    );
  }
  const pending = action.pending || uploads.busy;
  const drop = useCommentFileDrop(enabled && writable && !pending, attach);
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
              <CardAttachmentItem
                key={attachment.id}
                attachment={attachment}
                scope={scope}
                refresh={refresh}
              />
            ))}
          </ul>
        )}
        {enabled && writable && (
          <InlineFileTrigger
            label={t("cardNotes.attachFiles")}
            text={t("cardInspector.attach")}
            multiple
            disabled={pending}
            onFiles={attach}
          />
        )}
        {tooManyFiles && (
          <small role="status">
            {t("cardNotes.attachmentLimit", { count: cap })}
          </small>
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

function CardAttachmentItem({
  attachment,
  scope,
  refresh,
}: {
  attachment: Schema<"Attachment">;
  scope: Scope;
  refresh: () => Promise<unknown>;
}) {
  const { t } = useLocale();
  const action = useAction();
  const removal = useAttachmentRemoval(scope, attachment, refresh);
  return (
    <li>
      <Button
        variant="quiet"
        disabled={!attachment.available || action.pending}
        onClick={() =>
          void action.run(() => downloadAttachment(scope, attachment.id))
        }
      >
        {attachment.filename}
      </Button>
      {!attachment.available && (
        <span className="muted">{t("files.unavailable")}</span>
      )}
      {removal.trigger}
      <ErrorState error={action.error} />
      {removal.dialog}
    </li>
  );
}

const commentSeekLimit = 10;

export function useCommentAnchor(
  path: Scope & { card: string },
  anchor: string | null,
  comments: ReturnType<typeof useCardComments>,
) {
  const entries = readable(comments)?.pages.flatMap((page) => page.items) ?? [];
  const inPage = !!anchor && entries.some(({ id }) => id === anchor);
  const [seek, setSeek] = useState({ anchor, pages: 0 });
  const pages = seek.anchor === anchor ? seek.pages : 0;
  const { fetchNextPage, hasNextPage, isFetching, error: listError } = comments;
  const missing = !!anchor && !inPage && hasNextPage && !listError;
  useEffect(() => {
    if (!missing || isFetching || pages >= commentSeekLimit) return;
    setSeek({ anchor, pages: pages + 1 });
    void fetchNextPage({ cancelRefetch: false });
  }, [anchor, missing, isFetching, pages, fetchNextPage]);

  const generation = useScopeGeneration(path);
  const fallback = missing && pages >= commentSeekLimit;
  const target = useQuery({
    queryKey: discussionDetailKey(
      path,
      "cards",
      path.card,
      { id: anchor ?? "", revision: "latest" },
      generation,
    ),
    meta: { clearOnAccessLoss: true },
    enabled: fallback && !isFetching,
    queryFn: async ({ signal }) =>
      required(
        await api.GET(commentApi, {
          params: { path: { ...path, comment: anchor! } },
          signal,
          cache: "no-store",
        }),
      ),
  });
  const full = fallback ? readable(target) : undefined;
  const unavailable =
    fallback && (accessLost(target.error) || !!full?.deleted_at);
  const error = fallback && !unavailable ? target.error : undefined;
  const pinned =
    full && !unavailable && !error
      ? { ...full, body_bytes: utf8Size(full.body), body_truncated: false }
      : undefined;
  return {
    entries,
    pinned,
    found: inPage || !!pinned,
    unavailable,
    error,
    retry: target.refetch,
  };
}

export function CardDiscussion({
  scope,
  card,
  comments,
  writable,
  account,
  people,
  cardLink,
  boardReturn,
  refresh,
}: {
  scope: Scope;
  card: CardSnapshot;
  comments: ReturnType<typeof useCardComments>;
  writable: boolean;
  account: string;
  people: People;
  cardLink: (_id: string) => string;
  boardReturn?: ReturnContext;
  refresh: () => Promise<unknown>;
}) {
  const { t } = useLocale();
  const path = { ...scope, card: card.id };
  const channels = useQuery({
    ...channelsOptions(scope),
    enabled: card.linked_discussions.length > 0,
  });
  const { hash } = useLocation();
  const anchor = hash.startsWith("#comment-") ? hash.slice(9) : null;
  const {
    entries,
    pinned,
    found: anchored,
    unavailable: anchorUnavailable,
    error: anchorError,
    retry: retryAnchor,
  } = useCommentAnchor(path, anchor, comments);
  useLayoutEffect(() => {
    if (!anchored) return;
    // With cached comments this mounts before the parent dialog opens.
    const frame = requestAnimationFrame(() => {
      const target = document.getElementById(`comment-${anchor}`);
      target?.scrollIntoView({ block: "center" });
      target?.focus({ preventScroll: true });
    });
    return () => cancelAnimationFrame(frame);
  }, [anchor, anchored]);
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
  if (pinned) timeline.unshift({ comment: true, entry: pinned });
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
            to={`${cardLink(link.card_id)}#comment-${link.comment_id}`}
            state={boardReturn ? { boardReturn } : undefined}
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
        {anchorUnavailable && (
          <p className="muted" role="status">
            {t("cardNotes.linkedCommentUnavailable")}
          </p>
        )}
        <ErrorState error={anchorError} again={() => void retryAnchor()} />
        {!timeline.length && !comments.isPending && !comments.error && (
          <p className="muted">{t("cardNotes.noCommentsYet")}</p>
        )}
        <ol className="inspector-timeline">
          {timeline.map(({ comment, entry }) => (
            <li
              key={`${comment}:${entry.id}`}
              id={comment ? `comment-${entry.id}` : undefined}
              aria-current={comment && entry.id === anchor ? "true" : undefined}
              tabIndex={comment && entry.id === anchor ? -1 : undefined}
            >
              {comment ? (
                <CommentItem
                  comment={entry}
                  account={account}
                  writable={writable}
                  path={path}
                  people={people}
                  cardLink={cardLink}
                  boardReturn={boardReturn}
                  refresh={refresh}
                  refreshComments={() =>
                    comments.refetch({ throwOnError: true })
                  }
                />
              ) : (
                <ActivityEntry event={entry} people={people} />
              )}
            </li>
          ))}
        </ol>
        {comments.hasNextPage && !accessLost(comments.error) && (
          <Button
            disabled={comments.isFetching}
            onClick={() =>
              void comments.fetchNextPage({ cancelRefetch: false })
            }
          >
            {t("cardNotes.moreComments")}
          </Button>
        )}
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
        <bdi>{name}</bdi> {event.principal_kind === "agent" && <AgentLabel />}
        {" · "}
        <time dateTime={event.created_at}>
          {formatDate(locale, event.created_at)}
        </time>
      </small>
      {typeof note === "string" && note && <SafeMarkdown body={note} />}
    </div>
  );
}
