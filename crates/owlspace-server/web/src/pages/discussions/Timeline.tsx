import { useInfiniteQuery } from "@tanstack/react-query";
import { useRef, useState } from "react";
import { useSearchParams } from "react-router";
import type { People } from "../../api/boards";
import {
  channelApi,
  isDm,
  refreshDiscussions,
  sendMessage,
  type DiscussionPath,
} from "../../api/discussions";
import {
  ApiError,
  api,
  ensureOk,
  required,
  type Schema,
} from "../../api/session";
import { accessLost, readable, workspaceKey } from "../../api/workspace";
import { GuardPaused } from "../../components/LoopGuard";
import { ProjectPicker } from "../../components/ProjectPicker";
import {
  Button,
  Dialog,
  EmptyState,
  ErrorState,
  Field,
  Pill,
  Select,
  Skeleton,
  Textarea,
} from "../../components/ui/Primitives";
import { field, useAction } from "../../components/ui/action";
import { MessageRow } from "./Message";
import { ChannelSettings } from "./Settings";

type Snapshot = Schema<"ChannelSnapshot">;
type Mention = { id: string; label: string; kind: "agent" | "human" };
const pageSize = 50;

function Compose({
  path,
  channel,
  account,
  people,
  canWrite,
  onError,
}: {
  path: DiscussionPath;
  channel: Snapshot;
  account: string;
  people: People;
  canWrite: boolean;
  onError: (_error: unknown) => void;
}) {
  const [draft, setDraft] = useState("");
  const [mentions, setMentions] = useState<Mention[]>([]);
  const [showPicker, setShowPicker] = useState(false);
  const [uncertain, setUncertain] = useState(false);
  const [file, setFile] = useState<File | null>(null);
  const input = useRef<HTMLInputElement>(null);
  const textarea = useRef<HTMLTextAreaElement>(null);
  const action = useAction();
  const attempt = useRef<Parameters<typeof sendMessage>[2] | undefined>(
    undefined,
  );
  const mentionsAllowed = channel.kind !== "human_dm";
  const options: Mention[] = mentionsAllowed
    ? [
        ...people.roster
          .filter(
            (person) =>
              person.account_id !== account &&
              (channel.kind !== "private" ||
                channel.members.some(
                  (member) => member.account_id === person.account_id,
                )),
          )
          .map((person): Mention => ({
            id: person.account_id,
            label: person.display_name,
            kind: "human",
          })),
        ...(!canWrite
          ? []
          : people.agents
              .filter(
                (agent) =>
                  agent.credential_active &&
                  (channel.kind !== "private" ||
                    channel.members.some(
                      (member) => member.agent_id === agent.agent_id,
                    )) &&
                  (channel.kind !== "dm" ||
                    channel.dm_agent_id === agent.agent_id),
              )
              .map((agent): Mention => ({
                id: agent.agent_id,
                label: agent.name,
                kind: "agent",
              }))),
      ]
    : [];
  function send() {
    if (!draft.trim() && !file) return;
    const entry = attempt.current ?? {
      key: crypto.randomUUID(),
      file,
      body: {
        expected_thread_epoch: channel.thread_epoch,
        body: draft,
        mentioned_account_ids: mentions
          .filter(({ kind }) => kind === "human")
          .map(({ id }) => id),
        mentioned_agent_ids: mentions
          .filter(({ kind }) => kind === "agent")
          .map(({ id }) => id),
      },
    };
    attempt.current = entry;
    void action.run(async () => {
      try {
        await sendMessage(path, account, entry);
      } catch (error) {
        if (error instanceof ApiError && error.status < 500) {
          attempt.current = undefined;
          setUncertain(false);
        } else setUncertain(true);
        onError(error);
        if (error instanceof ApiError && error.status === 409)
          await refreshDiscussions(path);
        throw error;
      }
      attempt.current = undefined;
      setUncertain(false);
      setDraft("");
      setMentions([]);
      setFile(null);
      if (input.current) input.current.value = "";
      await refreshDiscussions(path);
    });
  }
  return (
    <>
      <form
        className="discussion-compose stack"
        onSubmit={(event) => {
          event.preventDefault();
          send();
        }}
      >
        <Field label="Message">
          <Textarea
            ref={textarea}
            value={draft}
            rows={3}
            maxLength={16384}
            disabled={action.pending || uncertain}
            placeholder="Write a message…"
            onChange={({ target }) => setDraft(target.value)}
          />
        </Field>
        {!!mentions.length && (
          <div className="row collab-wrap" aria-label="Selected mentions">
            {mentions.map((mention) => (
              <Button
                key={`${mention.kind}:${mention.id}`}
                variant="quiet"
                disabled={action.pending || uncertain}
                onClick={() =>
                  setMentions((items) =>
                    items.filter(({ id }) => id !== mention.id),
                  )
                }
              >
                @{mention.label} ×
              </Button>
            ))}
          </div>
        )}
        <div className="row spread collab-wrap">
          <div className="row collab-wrap">
            {!!options.length && (
              <Button
                disabled={action.pending || uncertain}
                onClick={() => setShowPicker(true)}
              >
                @ Mention
              </Button>
            )}
            {canWrite && (
              <label className="discussion-file-label">
                <span>Attach file</span>
                <input
                  ref={input}
                  type="file"
                  disabled={action.pending || uncertain}
                  onChange={({ target }) => setFile(target.files?.[0] ?? null)}
                />
              </label>
            )}
          </div>
          <Button
            type="submit"
            variant="primary"
            disabled={action.pending || (!file && !draft.trim())}
          >
            {action.pending
              ? "Sending…"
              : uncertain
                ? "Retry send"
                : "Send message"}
          </Button>
        </div>
        <ErrorState error={action.error} />
        {uncertain && (
          <p className="muted" role="status">
            Delivery is unconfirmed. Retry this message without creating a
            second submission.
          </p>
        )}
      </form>
      <Dialog
        open={showPicker}
        close={() => setShowPicker(false)}
        title="Mention someone"
      >
        <form
          className="stack"
          onSubmit={(event) => {
            event.preventDefault();
            const value = field(new FormData(event.currentTarget), "mention");
            const next = options.find(({ id }) => id === value);
            if (!next) return;
            setMentions((items) => [...items, next]);
            setDraft(
              (body) =>
                `${body}${body && !/\s$/u.test(body) ? " " : ""}@${next.label} `,
            );
            setShowPicker(false);
          }}
        >
          <Field label="Member or Agent">
            <Select name="mention" required>
              <option value="">Select a mention</option>
              {options
                .filter(
                  (option) => !mentions.some(({ id }) => id === option.id),
                )
                .map((option) => (
                  <option key={option.id} value={option.id}>
                    {option.label} ·{" "}
                    {option.kind === "agent" ? "Agent" : "Member"}
                  </option>
                ))}
            </Select>
          </Field>
          <Button type="submit" variant="primary">
            Insert mention
          </Button>
        </form>
      </Dialog>
    </>
  );
}

function AgentActivity({
  activity,
  path,
  people,
  canRetry,
  onError,
}: {
  activity: Schema<"ChannelAgentActivity">;
  path: DiscussionPath;
  people: People;
  canRetry: boolean;
  onError: (_error: unknown) => void;
}) {
  const action = useAction();
  const request = useRef<string | undefined>(undefined);
  const name =
    people.agents.find((agent) => agent.agent_id === activity.agent_id)?.name ??
    "Agent";
  return (
    <li className="collab-item">
      <div className="row collab-wrap spread">
        <div className="row collab-wrap">
          <strong>{name}</strong>
          <Pill>{activity.status === "thinking" ? "Thinking" : "Failed"}</Pill>
          {activity.status === "failed" && activity.reason && (
            <span>{activity.reason.replaceAll("_", " ")}</span>
          )}
        </div>
        {canRetry && activity.retryable && (
          <Button
            disabled={action.pending}
            onClick={() =>
              void action.run(async () => {
                const key = (request.current ??= crypto.randomUUID());
                try {
                  required(
                    await api.POST(
                      `${channelApi}/deliveries/{delivery}/retry`,
                      {
                        params: {
                          path: { ...path, delivery: activity.delivery_id },
                          header: { "Idempotency-Key": key },
                        },
                      },
                    ),
                  );
                } catch (error) {
                  if (error instanceof ApiError && error.status < 500)
                    request.current = undefined;
                  onError(error);
                  throw error;
                }
                await refreshDiscussions(path);
              })
            }
          >
            {action.pending ? "Retrying…" : "Retry"}
          </Button>
        )}
      </div>
      <ErrorState error={action.error} />
    </li>
  );
}

export function Timeline({
  path,
  channel,
  title,
  people,
  account,
  workspace,
  workspaceWrite,
  workspaceAdmin,
  readOnly,
  unread,
  cardLink,
  onError,
}: {
  path: DiscussionPath;
  channel: Snapshot;
  title: string;
  people: People;
  account: string;
  workspace: string;
  workspaceWrite: boolean;
  workspaceAdmin: boolean;
  readOnly: boolean;
  unread: boolean;
  cardLink: (_id: string) => string;
  onError: (_error: unknown) => void;
}) {
  const [settings, setSettings] = useState(false);
  const [newContext, setNewContext] = useState(false);
  const action = useAction();
  const [search] = useSearchParams();
  const canWrite = workspaceWrite && !channel.archived_at;
  const manager =
    canWrite &&
    !isDm(channel.kind) &&
    (workspaceAdmin ||
      channel.members.some(
        (member) => member.account_id === account && member.role === "manager",
      ));
  const canSend =
    !readOnly &&
    !channel.archived_at &&
    (isDm(channel.kind)
      ? channel.can_send === true
      : channel.posting_policy === "all_members" ||
        (channel.posting_policy === "writers_only" && canWrite) ||
        (channel.posting_policy === "managers_only" && manager));
  const history = useInfiniteQuery({
    queryKey: workspaceKey(path, "channels", path.channel, "history"),
    initialPageParam: 0,
    queryFn: async ({ pageParam, signal }) =>
      required(
        await api.GET(`${channelApi}/messages`, {
          params: { path, query: { after_seq: pageParam, limit: pageSize } },
          signal,
        }),
      ),
    getNextPageParam: (page) =>
      page.messages.length === pageSize ? page.messages.at(-1)?.seq : undefined,
  });
  const entries =
    readable(history)?.pages.flatMap((page) => page.messages) ?? [];
  const lastRead = entries.at(-1)?.seq;
  const refresh = (fn: () => Promise<void>) =>
    action.run(async () => {
      try {
        await fn();
      } catch (error) {
        onError(error);
        throw error;
      }
      await refreshDiscussions(path);
    });
  if (accessLost(history.error))
    return (
      <EmptyState
        title="Discussion unavailable"
        detail="The current account no longer has access to this discussion."
      />
    );
  return (
    <section className="discussion-thread" aria-label={title}>
      <header className="discussion-header stack">
        <div className="row spread collab-wrap">
          <div className="collab-name">
            <h2>{title}</h2>
            <span className="meta">
              {channel.kind === "dm"
                ? "Agent DM"
                : channel.kind === "human_dm"
                  ? "Human DM"
                  : `${channel.kind === "private" ? "Private" : "Public"} Channel`}
              {channel.archived_at && " · Archived"}
            </span>
          </div>
          <div className="row collab-wrap">
            {unread && lastRead !== undefined && (
              <Button
                disabled={action.pending}
                onClick={() =>
                  void refresh(async () => {
                    required(
                      await api.PUT(`${channelApi}/read-cursor`, {
                        params: { path },
                        body: { last_read_message_seq: lastRead },
                      }),
                    );
                  })
                }
              >
                Mark visible messages read
              </Button>
            )}
            {manager && (
              <Button onClick={() => setSettings(true)}>
                Channel settings
              </Button>
            )}
            {(manager || (channel.kind === "dm" && canSend)) && (
              <Button onClick={() => setNewContext(true)}>New context</Button>
            )}
          </div>
        </div>
        {channel.topic && <p>{channel.topic}</p>}
        {channel.kind === "dm" && canSend && (
          <ProjectPicker
            scope={path}
            label="Agent DM project"
            selection={channel.project_id ?? null}
            canSelect
            canManageProjects={canWrite}
            onSelect={async (project_id) => {
              required(
                await api.PATCH(channelApi, {
                  params: { path },
                  body: {
                    action: "set_project",
                    expected_revision: channel.revision,
                    project_id,
                  },
                }),
              );
              await refreshDiscussions(path);
            }}
          />
        )}
        {channel.loop_guard_paused === true && (
          <GuardPaused
            allowResume={manager}
            resume={async (key) => {
              ensureOk(
                (
                  await api.POST(`${channelApi}/loop-guard/resume`, {
                    params: { path, header: { "Idempotency-Key": key } },
                  })
                ).response,
              );
              await refreshDiscussions(path);
            }}
          />
        )}
        <ErrorState error={action.error ?? history.error} />
      </header>
      {history.isPending && <Skeleton label="Loading messages" />}
      {!history.isPending && !entries.length && (
        <EmptyState
          title="No messages yet"
          detail="Messages and context resets appear together in this timeline."
        />
      )}
      <ol className="discussion-messages">
        {entries.map((entry) =>
          entry.entry_kind === "context_divider" ? (
            <li key={entry.id} className="discussion-context">
              <span>New context</span>
              <time className="meta" dateTime={entry.created_at}>
                {new Date(entry.created_at).toLocaleString(undefined, {
                  dateStyle: "medium",
                  timeStyle: "short",
                })}
              </time>
            </li>
          ) : (
            <MessageRow
              key={entry.id}
              path={path}
              entry={entry}
              cardLink={cardLink}
              people={people}
              account={account}
              workspace={workspace}
              manager={manager}
              canWrite={canWrite}
              canSend={canSend}
              privateSource={channel.kind !== "public"}
              selected={search.get("message") === entry.id}
              onError={onError}
            />
          ),
        )}
      </ol>
      {history.hasNextPage && (
        <Button
          disabled={history.isFetchingNextPage}
          onClick={() => void history.fetchNextPage()}
        >
          Load next messages
        </Button>
      )}
      {channel.agent_activities.length > 0 && (
        <ul className="collab-list" aria-label="Agent activity">
          {channel.agent_activities.map((activity) => (
            <AgentActivity
              key={activity.delivery_id}
              activity={activity}
              path={path}
              people={people}
              canRetry={canWrite && canSend && !readOnly}
              onError={onError}
            />
          ))}
        </ul>
      )}
      {canSend ? (
        <Compose
          path={path}
          channel={channel}
          account={account}
          people={people}
          canWrite={canWrite}
          onError={onError}
        />
      ) : (
        <aside className="notice">
          This discussion is read-only for your account. History remains
          available.
        </aside>
      )}
      {settings && manager && (
        <ChannelSettings
          path={path}
          channel={channel}
          people={people}
          canManageProjects={canWrite}
          close={() => setSettings(false)}
          onError={onError}
        />
      )}
      <Dialog
        open={newContext}
        close={() => setNewContext(false)}
        title="Start new context"
        dismissible={!action.pending}
      >
        <p>
          Start a new Agent context. Existing messages stay visible above the
          divider.
        </p>
        <ErrorState error={action.error} />
        <Button
          disabled={action.pending}
          variant="primary"
          onClick={() =>
            void refresh(async () => {
              required(
                await api.POST(`${channelApi}/reset-thread`, {
                  params: { path },
                  body: { expected_thread_epoch: channel.thread_epoch },
                }),
              );
              setNewContext(false);
            })
          }
        >
          Start new context
        </Button>
      </Dialog>
    </section>
  );
}
