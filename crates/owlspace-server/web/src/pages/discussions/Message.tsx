import { ActionMenu } from "../../components/ui/ActionMenu";
import { formatDate } from "../../i18n/locale";
import { useLocale } from "../../i18n/provider";
import { AgentBadge, Avatar, Icon } from "../../components/ui";
import { useQuery } from "@tanstack/react-query";
import { useRef, useState } from "react";
import { Link } from "react-router";
import {
  boardsOptions,
  cardsOptions,
  columnsOptions,
  nextPosition,
  type People,
} from "../../api/boards";
import {
  channelApi,
  refreshDiscussions,
  type DiscussionPath,
} from "../../api/discussions";
import { api, required, type Schema } from "../../api/session";
import { boardApi, readable, workspaceKey } from "../../api/workspace";
import { refreshWorkspace } from "../../api/ws";
import { SafeMarkdown } from "../../components/SafeMarkdown";
import {
  Button,
  Dialog,
  ErrorState,
  Field,
  Input,
  Combobox,
  Option,
} from "../../components/ui";
import { field, useAction } from "../../components/ui/action";
import { AttachmentRow } from "../files/ChatFilesTab";

type Message = Schema<"Message">;
const route = `${channelApi}/messages/{message}` as const;

function LinkCard({
  path,
  message,
  close,
  onError,
}: {
  path: DiscussionPath;
  message: Message;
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
        <Button type="submit" disabled={action.pending} variant="primary">
          {t("message.linkCard")}
        </Button>
      </form>
    </Dialog>
  );
}

function CreateFromMessage({
  path,
  message,
  close,
  onError,
}: {
  path: DiscussionPath;
  message: Message;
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
          const data = new FormData(event.currentTarget);
          const column = backlog.find(
            (item) => item.id === field(data, "column"),
          );
          if (!column || !board || !readable(cards)) return;
          void action.run(async () => {
            try {
              required(
                await api.POST(`${boardApi}/cards`, {
                  params: { path: { ...path, board: board.id } },
                  body: {
                    title: field(data, "title"),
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
            maxLength={256}
            required
            defaultValue={
              message.body.trim().split("\n")[0]?.slice(0, 100) ?? ""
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
        <Button
          type="submit"
          disabled={
            action.pending || !board || !backlog.length || !readable(cards)
          }
          variant="primary"
        >
          {t("card.create")}
        </Button>
      </form>
    </Dialog>
  );
}

export function MessageRow({
  path,
  entry,
  continued,
  cardLink,
  people,
  account,
  workspace,
  manager,
  canWrite,
  canSend,
  privateSource,
  selected,
  onError,
}: {
  path: DiscussionPath;
  entry: Message;
  continued: boolean;
  cardLink: (_id: string) => string;
  people: People;
  account: string;
  workspace: string;
  manager: boolean;
  canWrite: boolean;
  canSend: boolean;
  privateSource: boolean;
  selected: boolean;
  onError: (_error: unknown) => void;
}) {
  const { locale, t } = useLocale();
  const [dialog, setDialog] = useState<"link" | "create">();
  const owns = entry.author_account_id === account;
  const agent = entry.author_account_id
    ? undefined
    : people.agents.find((item) => item.agent_id === entry.author_principal_id);
  const name = entry.author_account_id
    ? (people.roster.find(
        (person) => person.account_id === entry.author_account_id,
      )?.display_name ?? t("chat.authorMember"))
    : (agent?.name ?? t("discussions.agent"));
  const attachments = useQuery({
    queryKey: workspaceKey(
      path,
      "channels",
      path.channel,
      "attachments",
      entry.id,
    ),
    enabled: !entry.deleted_at,
    queryFn: async ({ signal }) =>
      required(
        await api.GET(`${route}/attachments`, {
          params: { path: { ...path, message: entry.id } },
          signal,
        }),
      ),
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
      aria-current={selected ? "true" : undefined}
      id={`message-${entry.id}`}
    >
      {!continued && (
        <div className="message-avatar">
          {entry.author_account_id ? (
            <Avatar name={name} />
          ) : (
            <AgentBadge name={name} status={agent?.presence ?? "unknown"} />
          )}
        </div>
      )}
      <div className="row discussion-author">
        <strong>{name}</strong>
        <time className="meta" dateTime={entry.created_at}>
          {formatDate(locale, entry.created_at, { timeStyle: "short" })}
        </time>
      </div>
      <div className="message-content">
        {entry.deleted_at ? (
          <span className="muted">{t("message.messageRemoved")}</span>
        ) : (
          <>
            <SafeMarkdown
              body={entry.body}
              linked={entry.linked_cards}
              cardLink={cardLink}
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
                    file={file}
                    account={account}
                    workspace={workspace}
                    canPromote={canWrite}
                    canDelete={canWrite && (manager || (owns && canSend))}
                    refresh={() => refreshDiscussions(path)}
                    privateSource={privateSource}
                  />
                ))}
              </ul>
            )}
            {canWrite && (
              <div className="discussion-message-actions">
                <div className="message-actions-desktop">
                  {owns && canSend && (
                    <Button
                      variant="quiet"
                      size="sm"
                      icon={<Icon name="link" />}
                      aria-label={t("message.linkCard")}
                      title={t("message.linkCard")}
                      onClick={() => setDialog("link")}
                    />
                  )}
                  <Button
                    variant="quiet"
                    size="sm"
                    icon={<Icon name="plus" />}
                    aria-label={t("message.createCardFromMessage")}
                    title={t("message.createCardFromMessage")}
                    onClick={() => setDialog("create")}
                  />
                </div>
                <div className="message-actions-mobile">
                  <ActionMenu label={t("common.moreActions")}>
                    {owns && canSend && (
                      <Button variant="quiet" onClick={() => setDialog("link")}>
                        {t("message.linkCard")}
                      </Button>
                    )}
                    <Button variant="quiet" onClick={() => setDialog("create")}>
                      {t("message.createCardFromMessage")}
                    </Button>
                  </ActionMenu>
                </div>
              </div>
            )}
          </>
        )}
      </div>
      {dialog === "link" && (
        <LinkCard
          path={path}
          message={entry}
          close={() => setDialog(undefined)}
          onError={onError}
        />
      )}
      {dialog === "create" && (
        <CreateFromMessage
          path={path}
          message={entry}
          close={() => setDialog(undefined)}
          onError={onError}
        />
      )}
    </li>
  );
}
