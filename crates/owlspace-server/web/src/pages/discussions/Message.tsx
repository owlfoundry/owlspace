import { useProfileTrigger } from "./ProfilePopover";
import { AgentLabel } from "../../components/AgentLabel";
import { MentionDeliveries } from "../../components/MentionDelivery";
import { ActionMenu } from "../../components/ui/ActionMenu";
import { formatDate } from "../../i18n/locale";
import { useLocale } from "../../i18n/provider";
import { AgentBadge, Avatar, Icon } from "../../components/ui";
import { useQuery } from "@tanstack/react-query";
import { useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { Link } from "react-router";
import {
  boardsOptions,
  cardsOptions,
  columnsOptions,
  nextPosition,
  type People,
} from "../../api/boards";
import { refreshDiscussions, type DiscussionPath } from "../../api/discussions";
import {
  applyChannelMessageEdit,
  channelHistoryBlockOptions,
  channelMessageApi as route,
  messageAttachmentsOptions,
} from "../../api/discussion-queries";
import { historyBlock } from "../../api/channel-history";
import { ValidationError } from "../../i18n/validation-error";
import { cardTitleLimit, scalarCount } from "../../api/text-limits";
import {
  DiscussionBodyActions,
  DiscussionCopyButton,
  useDiscussionBody,
} from "../../components/DiscussionBodyActions";
import {
  api,
  ApiError,
  ensureOk,
  queryClient,
  required,
  sessionProof,
  useScopeGeneration,
  type Schema,
} from "../../api/session";
import { boardApi, readable } from "../../api/workspace";
import { refreshWorkspace } from "../../api/ws";
import { SafeMarkdown } from "../../components/SafeMarkdown";
import { useDiscussionFormatting } from "./Formatting";
import {
  Button,
  Dialog,
  ErrorState,
  Field,
  Input,
  Textarea,
  Combobox,
  Option,
} from "../../components/ui";
import { field, useAction } from "../../components/ui/action";
import {
  writablePromoteTargets,
  type PromoteOrg,
} from "../../api/space-files-model";
import { agentRuntimeIcon } from "../fleet/Runtime";
import { AttachmentRow } from "../files/ChatFilesTab";

type Message = Schema<"Message">;

type MessageBodyCheck = Pick<
  ReturnType<typeof useDiscussionBody<Message>>,
  "complete" | "loading" | "load" | "error"
>;

function MessageReviewStatus({ check }: { check: MessageBodyCheck }) {
  const { t } = useLocale();
  if (check.complete) return null;
  return (
    <div role="status">
      {check.loading ? (
        <span>{t("common.refreshing")}</span>
      ) : (
        <ErrorState
          error={check.error}
          {...(check.load && { again: check.load })}
        />
      )}
    </div>
  );
}

function LinkCard({
  path,
  message,
  bodyCheck,
  close,
  onError,
}: {
  path: DiscussionPath;
  message: Message;
  bodyCheck: MessageBodyCheck;
  close: () => void;
  onError: (_error: unknown) => void;
}) {
  const { t } = useLocale();
  const cards = useQuery(cardsOptions(path));
  const action = useAction();
  const attempt = useRef<{ id: string; key: string } | undefined>(undefined);
  return (
    <Dialog
      open
      title={t("message.linkACard")}
      close={close}
      dismissible={!action.pending}
    >
      <form
        className="stack"
        onSubmit={(event) => {
          event.preventDefault();
          if (!bodyCheck.complete) return;
          const id = field(new FormData(event.currentTarget), "card");
          if (!id) return;
          const key =
            id === attempt.current?.id
              ? attempt.current.key
              : crypto.randomUUID();
          attempt.current = { id, key };
          void action.run(async () => {
            try {
              required(
                await api.PATCH(route, {
                  params: {
                    path: { ...path, message: message.id },
                    header: { "Idempotency-Key": key },
                  },
                  body: {
                    expected_revision: message.revision,
                    body: message.body,
                    mentioned_account_ids: message.mentioned_account_ids,
                    mentioned_agent_ids: message.mentioned_agent_ids,
                    card_ids: [
                      ...new Set([
                        id,
                        ...message.link_locations
                          .filter(({ source }) => source === "explicit")
                          .map(({ card_id }) => card_id),
                      ]),
                    ],
                  },
                }),
              );
            } catch (error) {
              onError(error);
              throw error;
            }
            close();
            await refreshDiscussions(path);
          });
        }}
      >
        <Field label={t("nav.card")}>
          <Combobox name="card" required>
            <Option value="">{t("message.selectACard")}</Option>
            {readable(cards)?.map((card) => (
              <Option key={card.id} value={card.id}>
                #{card.card_number} {card.title}
              </Option>
            ))}
          </Combobox>
        </Field>
        <ErrorState error={cards.error ?? action.error} />
        <MessageReviewStatus check={bodyCheck} />
        <Button
          type="submit"
          disabled={action.pending || !bodyCheck.complete}
          variant="primary"
        >
          {t("message.linkCard")}
        </Button>
      </form>
    </Dialog>
  );
}

function CreateFromMessage({
  path,
  message,
  bodyCheck,
  close,
  onError,
}: {
  path: DiscussionPath;
  message: Message;
  bodyCheck: MessageBodyCheck;
  close: () => void;
  onError: (_error: unknown) => void;
}) {
  const { t } = useLocale();
  const boards = useQuery(boardsOptions(path));
  const [boardId, setBoardId] = useState("");
  const columns = useQuery({
    ...columnsOptions(path, boardId),
    enabled: !!boardId,
  });
  const cards = useQuery({ ...cardsOptions(path), enabled: !!boardId });
  const board = readable(boards)?.find((item) => item.id === boardId);
  const backlog =
    readable(columns)?.filter(({ category }) => category === "backlog") ?? [];
  const action = useAction();
  const suggestedTitle = message.body.trim().split("\n", 1)[0] ?? "";
  return (
    <Dialog
      open
      title={t("message.createCardFromMessage")}
      close={close}
      dismissible={!action.pending}
    >
      <form
        className="stack"
        onSubmit={(event) => {
          event.preventDefault();
          if (!bodyCheck.complete) return;
          const data = new FormData(event.currentTarget);
          const column = backlog.find(
            (item) => item.id === field(data, "column"),
          );
          if (!column || !board || !readable(cards)) return;
          void action.run(async () => {
            const title = field(data, "title");
            if (scalarCount(title) > cardTitleLimit)
              throw new ValidationError("card.titleLimit");
            try {
              required(
                await api.POST(`${boardApi}/cards`, {
                  params: { path: { ...path, board: board.id } },
                  body: {
                    title,
                    column_id: column.id,
                    position: nextPosition(readable(cards) ?? [], column.id),
                    expected_board_revision: board.revision,
                    expected_column_revision: column.revision,
                    source_channel_id: path.channel,
                    source_message_id: message.id,
                  },
                }),
              );
            } catch (error) {
              onError(error);
              throw error;
            }
            close();
            await refreshWorkspace(path, `board:${board.id}`);
          });
        }}
      >
        <Field label={t("card.title")}>
          <Input
            name="title"
            required
            defaultValue={
              scalarCount(suggestedTitle) <= cardTitleLimit
                ? suggestedTitle
                : ""
            }
          />
        </Field>
        <Field label={t("message.board")}>
          <Combobox
            value={boardId}
            onValueChange={(nextValue) => setBoardId(nextValue)}
            required
          >
            <Option value="">{t("message.selectABoard")}</Option>
            {readable(boards)?.map((item) => (
              <Option key={item.id} value={item.id}>
                {item.name}
              </Option>
            ))}
          </Combobox>
        </Field>
        {board && (
          <Field label={t("message.backlogColumn")}>
            <Combobox name="column" key={board.id} required>
              {backlog.map((column) => (
                <Option key={column.id} value={column.id}>
                  {column.name}
                </Option>
              ))}
            </Combobox>
          </Field>
        )}
        <ErrorState
          error={action.error ?? boards.error ?? columns.error ?? cards.error}
        />
        <MessageReviewStatus check={bodyCheck} />
        <Button
          type="submit"
          disabled={
            action.pending ||
            !bodyCheck.complete ||
            !board ||
            !backlog.length ||
            !readable(cards)
          }
          variant="primary"
        >
          {t("card.create")}
        </Button>
      </form>
    </Dialog>
  );
}

function OwnMessageDialog({
  kind,
  message,
  path,
  account,
  generation,
  stale,
  close,
  onError,
}: {
  kind: "edit" | "delete";
  message: Message;
  path: DiscussionPath;
  account: string;
  generation: number;
  stale: boolean;
  close: () => void;
  onError: (_error: unknown) => void;
}) {
  const { t } = useLocale();
  const [draft, setDraft] = useState(message.body);
  const action = useAction();
  const formatting = useDiscussionFormatting(draft, setDraft, action.pending);
  const deleting = kind === "delete";
  const title = t(deleting ? "message.delete" : "message.edit");
  return (
    <Dialog open title={title} close={close} dismissible={!action.pending}>
      <form
        className="stack"
        onSubmit={(event) => {
          event.preventDefault();
          if (stale) return;
          void action.run(async () => {
            try {
              const params = { path: { ...path, message: message.id } };
              if (deleting) {
                ensureOk(
                  (
                    await api.DELETE(route, {
                      params: {
                        ...params,
                        query: { expected_revision: message.revision },
                      },
                    })
                  ).response,
                );
              } else {
                const proof = sessionProof(account, path);
                const edited = required(
                  await api.PATCH(route, {
                    params,
                    headers: proof(),
                    body: {
                      expected_revision: message.revision,
                      body: draft,
                      mentioned_account_ids: message.mentioned_account_ids,
                      mentioned_agent_ids: message.mentioned_agent_ids,
                      card_ids: [
                        ...new Set(
                          message.link_locations
                            .filter(({ source }) => source === "explicit")
                            .map(({ card_id }) => card_id),
                        ),
                      ],
                    },
                  }),
                );
                await applyChannelMessageEdit(
                  queryClient,
                  params.path,
                  generation,
                  edited,
                  proof,
                );
              }
            } catch (error) {
              onError(error);
              if (error instanceof ApiError && error.status === 409)
                await refreshDiscussions(path);
              throw error;
            }
            await refreshDiscussions(path);
            close();
          });
        }}
      >
        {deleting ? (
          <p>{t("message.deleteDetail")}</p>
        ) : (
          <div className="discussion-edit">
            {formatting.tools}
            <Field label={t("chat.message")}>
              <Textarea
                {...formatting.textarea}
                autoFocus
                rows={5}
                maxLength={16384}
                readOnly={action.pending}
                value={draft}
                onKeyDown={formatting.onKeyDown}
                onChange={(event) => setDraft(event.currentTarget.value)}
              />
            </Field>
          </div>
        )}
        <ErrorState error={action.error} />
        {stale && <small role="status">{t("message.changed")}</small>}
        <div className="row form-actions">
          <Button onClick={close} disabled={action.pending}>
            {t("common.cancel")}
          </Button>
          <Button
            variant={deleting ? "danger" : "primary"}
            type="submit"
            disabled={
              action.pending || stale || (!deleting && draft === message.body)
            }
          >
            {deleting ? title : t("common.save")}
          </Button>
        </div>
      </form>
    </Dialog>
  );
}

export function ReplyPreview({
  parent,
  people,
}: {
  parent: Schema<"MessageSummary"> | undefined;
  people: People;
}) {
  const { t } = useLocale();
  if (!parent) return <span>{t("message.viewOriginal")}</span>;
  if (parent.deleted_at) return <span>{t("message.messageRemoved")}</span>;
  const name = parent.author_account_id
    ? (people.roster.find(
        (person) => person.account_id === parent.author_account_id,
      )?.display_name ?? t("chat.authorMember"))
    : (people.agents.find(
        (agent) => agent.agent_id === parent.author_principal_id,
      )?.name ?? t("discussions.agent"));
  return (
    <span>
      <strong>{t("message.replyingTo", { name })}</strong>{" "}
      {!parent.author_account_id && parent.author_principal_id && (
        <AgentLabel />
      )}
      {" · "}
      {parent.body.trim() || t("message.attachmentOnly")}
    </span>
  );
}

function ProfileTrigger({
  target,
  className,
  children,
}: {
  target: Parameters<typeof useProfileTrigger>[0];
  className: string;
  children: ReactNode;
}) {
  const { t } = useLocale();
  const trigger = useProfileTrigger(target);
  return trigger && target ? (
    <button
      type="button"
      className={className}
      aria-label={t("discussions.profileFor", { name: target.name })}
      {...trigger}
    >
      {children}
    </button>
  ) : (
    <span className={className}>{children}</span>
  );
}

export function MessageRow({
  path,
  org,
  entry: summary,
  dmAgentName,
  parent,
  reply,
  continued,
  cardLink,
  people,
  account,
  workspace,
  canWrite,
  canSend,
  attachmentsEnabled,
  inView,
  privateSource,
  selected,
  onError,
}: {
  path: DiscussionPath;
  org: PromoteOrg;
  entry: Schema<"MessageSummary">;
  dmAgentName?: string | null | undefined;
  parent: Schema<"MessageSummary"> | undefined;
  reply: (() => void) | undefined;
  continued: boolean;
  cardLink: (_id: string) => string;
  people: People;
  account: string;
  workspace: string;
  canWrite: boolean;
  canSend: boolean;
  attachmentsEnabled: boolean;
  inView: boolean;
  privateSource: boolean;
  selected: boolean;
  onError: (_error: unknown) => void;
}) {
  const { locale, t } = useLocale();
  const [dialog, setDialog] = useState<{
    kind: "link" | "create";
    id: string;
    revision: number;
    generation: number;
  }>();
  const generation = useScopeGeneration(path);
  const block = channelHistoryBlockOptions(
    path,
    generation,
    historyBlock(summary.seq),
    true,
  );
  const body = useDiscussionBody<Message>({
    scope: path,
    domain: "channels",
    owner: path.channel,
    summary,
    deleted: !!summary.deleted_at,
    fetchDetail: async (signal) =>
      required(
        await api.GET(route, {
          params: {
            path: { ...path, message: summary.id },
            query: { expected_revision: summary.revision },
          },
          signal,
          cache: "no-store",
        }),
      ),
    refresh: async () => {
      await queryClient.cancelQueries({
        queryKey: block.queryKey,
        exact: true,
      });
      await queryClient.fetchQuery({ ...block, staleTime: 0 });
    },
  });
  const entry = body.value;
  const owns = entry.author_account_id === account;
  const [ownDialog, setOwnDialog] = useState<{
    kind: "edit" | "delete";
    message: Message;
    generation: number;
  }>();
  const canEdit = canSend && owns && !entry.deleted_at && !body.unavailable;
  useLayoutEffect(() => {
    if (ownDialog && (!canEdit || ownDialog.generation !== generation))
      setOwnDialog(undefined);
  }, [ownDialog, canEdit, generation]);
  const ownActions = (icons: boolean) =>
    canEdit &&
    (["edit", "delete"] as const).map((kind) => {
      const label = t(kind === "edit" ? "message.edit" : "message.delete");
      return (
        <Button
          key={kind}
          variant={kind === "delete" ? "quiet-danger" : "quiet"}
          className={icons ? "message-action" : undefined}
          icon={
            icons ? (
              <Icon name={kind === "edit" ? "edit" : "trash"} />
            ) : undefined
          }
          aria-label={icons ? label : undefined}
          title={icons ? label : undefined}
          disabled={!body.complete}
          onClick={() =>
            body.complete &&
            setOwnDialog({ kind, message: body.complete, generation })
          }
        >
          {!icons && label}
        </Button>
      );
    });
  const reviewed =
    dialog &&
    body.reviewed &&
    canWrite &&
    (dialog.kind === "create" || (owns && canSend)) &&
    dialog.id === entry.id &&
    dialog.revision === entry.revision &&
    dialog.generation === body.generation
      ? dialog.kind
      : undefined;
  useLayoutEffect(() => {
    if (dialog && !reviewed) setDialog(undefined);
  }, [dialog, reviewed]);
  const open = (kind: "link" | "create") => {
    if (body.complete)
      setDialog({
        kind,
        id: body.complete.id,
        revision: body.complete.revision,
        generation: body.generation,
      });
  };
  const agent = entry.author_account_id
    ? undefined
    : people.agents.find((item) => item.agent_id === entry.author_principal_id);
  const member = entry.author_account_id
    ? people.roster.find(
        (person) => person.account_id === entry.author_account_id,
      )
    : undefined;
  const name = entry.author_account_id
    ? (member?.display_name ?? t("chat.authorMember"))
    : (agent?.name ?? dmAgentName ?? t("discussions.agent"));
  const target = entry.author_account_id
    ? { kind: "human" as const, id: entry.author_account_id, name }
    : entry.author_principal_id
      ? { kind: "agent" as const, id: entry.author_principal_id, name }
      : null;
  const agentIcon = agent
    ? agentRuntimeIcon(agent.observed_runtime_state?.effective.harness)
    : undefined;
  const attachments = useQuery({
    ...messageAttachmentsOptions({ ...path, message: entry.id }, generation),
    enabled:
      inView && attachmentsEnabled && !entry.deleted_at && !body.unavailable,
  });
  const links = new Set(
    entry.link_locations
      .filter(({ source }) => source !== "body_ref")
      .map(({ card_id }) => card_id),
  );
  return (
    <li
      className="discussion-message"
      data-continued={continued || undefined}
      data-message-seq={entry.seq}
      data-message-body-complete={body.complete ? "true" : undefined}
      aria-current={selected ? "true" : undefined}
      id={`message-${entry.id}`}
    >
      {!continued && (
        <ProfileTrigger
          target={target}
          className="message-avatar profile-trigger"
        >
          {entry.author_account_id ? (
            <Avatar name={name} src={member?.avatar_url} />
          ) : (
            <AgentBadge
              name={name}
              status={agent?.presence ?? "unknown"}
              {...agentIcon}
            />
          )}
        </ProfileTrigger>
      )}
      <div className="row discussion-author">
        <ProfileTrigger
          target={continued ? null : target}
          className="profile-trigger message-author-name"
        >
          <strong>
            <bdi>{name}</bdi>
          </strong>
        </ProfileTrigger>
        {!entry.author_account_id && entry.author_principal_id && (
          <AgentLabel />
        )}
        <time className="meta" dateTime={entry.created_at}>
          {formatDate(locale, entry.created_at, { timeStyle: "short" })}
        </time>
      </div>
      <div className="message-content">
        {entry.deleted_at ? (
          <span className="muted">{t("message.messageRemoved")}</span>
        ) : body.unavailable ? (
          <DiscussionBodyActions state={body} bodyBytes={summary.body_bytes} />
        ) : (
          <>
            {entry.reply_to_message_id && (
              <Link
                className="message-reply"
                to={`?message=${entry.reply_to_message_id}`}
              >
                <Icon name="reply" />
                <ReplyPreview parent={parent} people={people} />
              </Link>
            )}
            <SafeMarkdown
              body={entry.body}
              linked={entry.linked_cards}
              cardLink={cardLink}
            />
            <DiscussionBodyActions
              state={body}
              bodyBytes={summary.body_bytes}
            />
            <MentionDeliveries
              deliveries={entry.mention_deliveries}
              agents={people.agents}
            />
            {!!links.size && (
              <ul
                className="discussion-card-strip"
                aria-label={t("message.linkedCards")}
              >
                {entry.linked_cards
                  .filter(({ card_id }) => links.has(card_id))
                  .map((card) => (
                    <li key={card.card_id}>
                      <Link
                        className="inline-card-link"
                        to={cardLink(card.card_id)}
                      >
                        #{card.card_number} {card.title}
                      </Link>
                    </li>
                  ))}
              </ul>
            )}
            {(readable(attachments)?.length ?? 0) > 0 && (
              <ul
                className="collab-list"
                aria-label={t("message.messageFiles")}
              >
                {readable(attachments)?.map((file) => (
                  <AttachmentRow
                    key={file.id}
                    scope={path}
                    org={org}
                    file={file}
                    account={account}
                    workspace={workspace}
                    canPromote={
                      writablePromoteTargets(org, path.workspace).scopes
                        .length > 0
                    }
                    refresh={() => refreshDiscussions(path)}
                    privateSource={privateSource}
                  />
                ))}
              </ul>
            )}
            <span className="sr-only" role="status">
              {body.copied ? t("common.copied") : ""}
            </span>
            <div className="discussion-message-actions">
              <div
                className="message-actions-desktop"
                role="group"
                aria-label={t("message.actions")}
              >
                {reply && (
                  <Button
                    variant="quiet"
                    className="message-action"
                    icon={<Icon name="reply" />}
                    aria-label={t("message.reply")}
                    title={t("message.reply")}
                    onClick={reply}
                  />
                )}
                <Button
                  variant="quiet"
                  className="message-action"
                  icon={<Icon name={body.copied ? "check" : "copy"} />}
                  aria-label={t("discussionBody.copy")}
                  title={t(
                    body.copied ? "common.copied" : "discussionBody.copy",
                  )}
                  disabled={!body.complete?.body || body.copyPending}
                  onClick={body.copy}
                />
                {canWrite && owns && canSend && (
                  <Button
                    variant="quiet"
                    className="message-action"
                    icon={<Icon name="link" />}
                    aria-label={t("message.linkCard")}
                    title={t("message.linkCard")}
                    disabled={!body.complete}
                    onClick={() => open("link")}
                  />
                )}
                {canWrite && (
                  <Button
                    variant="quiet"
                    className="message-action"
                    icon={<Icon name="cardPlus" />}
                    aria-label={t("message.createCardFromMessage")}
                    title={t("message.createCardFromMessage")}
                    disabled={!body.complete}
                    onClick={() => open("create")}
                  />
                )}
                {ownActions(true)}
              </div>
              <div className="message-actions-mobile">
                <ActionMenu label={t("common.moreActions")}>
                  {reply && (
                    <Button
                      variant="quiet"
                      icon={<Icon name="reply" />}
                      onClick={reply}
                    >
                      {t("message.reply")}
                    </Button>
                  )}
                  {ownActions(false)}
                  <DiscussionCopyButton state={body} />
                  {canWrite && owns && canSend && (
                    <Button
                      variant="quiet"
                      disabled={!body.complete}
                      onClick={() => open("link")}
                    >
                      {t("message.linkCard")}
                    </Button>
                  )}
                  {canWrite && (
                    <Button
                      variant="quiet"
                      disabled={!body.complete}
                      onClick={() => open("create")}
                    >
                      {t("message.createCardFromMessage")}
                    </Button>
                  )}
                </ActionMenu>
              </div>
            </div>
          </>
        )}
      </div>
      {canEdit && ownDialog?.generation === generation && (
        <OwnMessageDialog
          {...ownDialog}
          path={path}
          account={account}
          close={() => setOwnDialog(undefined)}
          stale={entry.revision !== ownDialog.message.revision}
          onError={onError}
        />
      )}
      {reviewed === "link" && body.reviewed && (
        <LinkCard
          path={path}
          message={body.reviewed}
          bodyCheck={body}
          close={() => setDialog(undefined)}
          onError={onError}
        />
      )}
      {reviewed === "create" && body.reviewed && (
        <CreateFromMessage
          path={path}
          message={body.reviewed}
          bodyCheck={body}
          close={() => setDialog(undefined)}
          onError={onError}
        />
      )}
    </li>
  );
}
