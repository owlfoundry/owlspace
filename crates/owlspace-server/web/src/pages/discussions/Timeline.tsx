import { codeLabel } from "../../i18n/labels";
import { historyEntries } from "../../api/channel-history";
import { channelHistoryOptions } from "../../api/discussion-queries";
import { WorkBar } from "../../shell/WorkBar";
import { ActionMenu } from "../../components/ui/ActionMenu";
import { discussionIdentity } from "../../api/discussion-identity";
import { formatDate } from "../../i18n/locale";
import { useLocale } from "../../i18n/provider";
import { RefreshCue, SurfaceSkeleton } from "../../components/ui/Loading";
import { useInfiniteQuery } from "@tanstack/react-query";
import { Fragment, useEffect, useLayoutEffect, useRef, useState } from "react";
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
  useScopeGeneration,
  useCapabilities,
  type Schema,
} from "../../api/session";
import { accessLost, readable } from "../../api/workspace";
import { GuardPaused } from "../../components/LoopGuard";
import { ProjectPicker } from "../../components/ProjectPicker";
import { formatBytes } from "../../api/format";
import {
  AgentBadge,
  Avatar,
  Composer,
  InlineFileTrigger,
  MentionPicker,
  Icon,
  Button,
  Dialog,
  EmptyState,
  ErrorState,
  Pill,
} from "../../components/ui";
import { useAction } from "../../components/ui/action";
import { MessageRow } from "./Message";
import { ChannelSettings } from "./Settings";

type Snapshot = Schema<"ChannelSnapshot">;
type Mention = {
  id: string;
  label: string;
  kind: "agent" | "human";
  presence?: Schema<"AgentPresence">;
};

function Compose({
  path,
  channel,
  account,
  people,
  canWrite,
  attachmentsEnabled,
  onError,
  onSent,
}: {
  path: DiscussionPath;
  channel: Snapshot;
  account: string;
  people: People;
  canWrite: boolean;
  attachmentsEnabled: boolean;
  onSent: () => Promise<unknown>;
  onError: (_error: unknown) => void;
}) {
  const { locale, t } = useLocale();
  const [draft, setDraft] = useState("");
  const [mentions, setMentions] = useState<Mention[]>([]);
  const [uncertain, setUncertain] = useState(false);
  const [file, setFile] = useState<File | null>(null);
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
              channel.kind !== "dm" &&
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
                presence: agent.presence,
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
      await onSent();
      await refreshDiscussions(path);
    });
  }
  const locked = action.pending || uncertain;
  return (
    <Composer
      label={t("chat.message")}
      textarea={{
        ref: textarea,
        value: draft,
        maxLength: 16384,
        rows: 1,
        onKeyDown: (event) => {
          if (
            event.key !== "Enter" ||
            event.shiftKey ||
            event.nativeEvent.isComposing ||
            event.keyCode === 229
          )
            return;
          event.preventDefault();
          if (!locked && (draft.trim() || file))
            event.currentTarget.form?.requestSubmit();
        },
        disabled: locked,
        placeholder: t("timeline.writeAMessage"),
        onChange: ({ currentTarget }) => setDraft(currentTarget.value),
      }}
      onSubmit={send}
      submit={
        action.pending
          ? t("chat.sending")
          : uncertain
            ? t("chat.retrySend")
            : t("chat.send")
      }
      submitDisabled={!file && !draft.trim()}
      busy={action.pending}
      attachments={
        mentions.length > 0 && (
          <div className="picker-chips" aria-label={t("chat.mentions")}>
            {mentions.map((mention) => (
              <button
                className="picker-chip"
                key={`${mention.kind}:${mention.id}`}
                type="button"
                disabled={locked}
                aria-label={t("chat.removeMention", { name: mention.label })}
                onClick={() =>
                  setMentions((items) =>
                    items.filter(({ id }) => id !== mention.id),
                  )
                }
              >
                <span>@{mention.label}</span>
                <Icon name="close" />
              </button>
            ))}
          </div>
        )
      }
      tools={
        <>
          {canWrite &&
            (attachmentsEnabled ? (
              <InlineFileTrigger
                disabled={locked}
                multiple={false}
                onFiles={([next]) => setFile(next ?? null)}
                attachments={
                  file
                    ? [
                        {
                          key: file.name,
                          name: file.name,
                          detail: formatBytes(file.size, locale),
                          remove: () => setFile(null),
                        },
                      ]
                    : []
                }
              />
            ) : (
              <small className="muted">{t("files.notConfigured")}</small>
            ))}
          <MentionPicker
            disabled={locked}
            options={options
              .filter((option) => !mentions.some(({ id }) => id === option.id))
              .map((option) => ({
                value: option.id,
                label: option.label,
                description: t(
                  option.kind === "agent"
                    ? "discussions.agent"
                    : "chat.authorMember",
                ),
                icon:
                  option.kind === "agent" ? (
                    <AgentBadge
                      name={option.label}
                      status={option.presence ?? "unknown"}
                    />
                  ) : (
                    <Avatar name={option.label} />
                  ),
              }))}
            choose={(value) => {
              const next = options.find(({ id }) => id === value);
              if (!next) return;
              setMentions((items) => [...items, next]);
              setDraft(
                (body) =>
                  `${body}${body && !/\s$/u.test(body) ? " " : ""}@${next.label} `,
              );
              textarea.current?.focus();
            }}
          />
        </>
      }
    >
      <ErrorState error={action.error} />
      {uncertain && (
        <p className="muted" role="status">
          {t("timeline.deliveryIsUnconfirmedRetryThisMessageWithout")}
        </p>
      )}
    </Composer>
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
  const { t } = useLocale();
  const action = useAction();
  const request = useRef<string | undefined>(undefined);
  const name =
    people.agents.find((agent) => agent.agent_id === activity.agent_id)?.name ??
    t("discussions.agent");
  const reason = activity.intervention_reason ?? activity.reason;
  return (
    <li className="collab-item">
      <div className="row collab-wrap spread">
        <div className="row collab-wrap">
          <strong>{name}</strong>
          <Pill>
            {activity.intervention_reason
              ? codeLabel(t, activity.intervention_reason)
              : activity.status === "thinking"
                ? t("timeline.thinking")
                : t("timeline.failed")}
          </Pill>
          {activity.status === "failed" &&
            reason &&
            !activity.intervention_reason && (
              <span>{codeLabel(t, reason)}</span>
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
            {action.pending ? t("timeline.retrying") : t("timeline.retry")}
          </Button>
        )}
      </div>
      <ErrorState error={action.error} />
    </li>
  );
}

function timelineScroller(history: HTMLDivElement) {
  // The history is its own viewport in the desktop shell. On smaller
  // screens, the entire discussion participates in document scrolling.
  return getComputedStyle(history).overflowY === "visible"
    ? (document.scrollingElement ?? history)
    : history;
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
  const { locale, t } = useLocale();
  const attachmentsEnabled =
    useCapabilities(true).data?.space_files_enabled === true;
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
  const generation = useScopeGeneration(path);
  const history = useInfiniteQuery(channelHistoryOptions(path, generation));
  const pages = readable(history)?.pages ?? [];
  const entries = historyEntries(pages);
  const first = entries[0];
  const lastRead = entries.at(-1)?.seq;
  const viewport = useRef<HTMLDivElement>(null);
  const stickToEnd = useRef(true);
  const tail = useRef<number | undefined>(undefined);
  const prependAnchor = useRef<{ id: string; top: number } | undefined>(
    undefined,
  );
  const anchor = search.get("message");
  const anchorFound = !!anchor && entries.some(({ id }) => id === anchor);
  const followedAnchor = useRef<string | null>(null);
  const [seek, setSeek] = useState({ id: anchor, pages: 0 });
  const seekPages = seek.id === anchor ? seek.pages : 0;
  const hasNewer = pages.at(-1)?.has_more === true;
  const anchorMissing =
    !!anchor &&
    !anchorFound &&
    history.isSuccess &&
    !history.isFetching &&
    (!history.hasPreviousPage || seekPages >= 10);
  const [jump, setJump] = useState(false);
  const [dmProject, setDmProject] = useState(false);
  const identity = discussionIdentity(channel, account, people, t);
  const day = (at: string) => formatDate(locale, at, { dateStyle: "full" });
  const {
    fetchNextPage,
    fetchPreviousPage,
    hasPreviousPage,
    isFetching,
    error,
  } = history;
  useEffect(() => {
    if (isFetching || error) return;
    if (hasNewer) {
      void fetchNextPage({ cancelRefetch: false });
    } else if (anchor && !anchorFound && hasPreviousPage && seekPages < 10) {
      setSeek({ id: anchor, pages: seekPages + 1 });
      void fetchPreviousPage({ cancelRefetch: false });
    }
  }, [
    anchor,
    anchorFound,
    hasPreviousPage,
    hasNewer,
    seekPages,
    isFetching,
    error,
    fetchNextPage,
    fetchPreviousPage,
  ]);
  function loadEarlier() {
    const item = first && document.getElementById(`message-${first.id}`);
    if (item)
      prependAnchor.current = {
        id: item.id,
        top: item.getBoundingClientRect().top,
      };
    void fetchPreviousPage({ cancelRefetch: false });
  }
  function jumpToLatest() {
    const panel = viewport.current;
    if (!panel) return;
    const scroller = timelineScroller(panel);
    scroller.scrollTop = scroller.scrollHeight;
    stickToEnd.current = true;
    setJump(false);
  }
  useEffect(() => {
    const update = () => {
      const panel = viewport.current;
      if (!panel) return;
      const scroller = timelineScroller(panel);
      if (scroller === panel) return;
      stickToEnd.current =
        scroller.scrollHeight - scroller.scrollTop - scroller.clientHeight < 42;
      if (stickToEnd.current) setJump(false);
    };
    window.addEventListener("scroll", update, { passive: true });
    return () => window.removeEventListener("scroll", update);
  }, []);
  useLayoutEffect(() => {
    const panel = viewport.current;
    if (!panel) return;
    const scroller = timelineScroller(panel);
    const initial = tail.current === undefined;
    const appended = lastRead !== undefined && lastRead > (tail.current ?? 0);
    const prepend = prependAnchor.current;
    if (
      prepend &&
      (first?.id !== prepend.id.slice("message-".length) ||
        !history.isFetchingPreviousPage)
    ) {
      const item = document.getElementById(prepend.id);
      if (item)
        scroller.scrollTop += item.getBoundingClientRect().top - prepend.top;
      prependAnchor.current = undefined;
    } else if (anchorFound && followedAnchor.current !== anchor) {
      document
        .getElementById(`message-${anchor}`)
        ?.scrollIntoView({ block: "center" });
      followedAnchor.current = anchor;
      stickToEnd.current = false;
    } else if (
      (!anchor || anchorMissing || followedAnchor.current === anchor) &&
      (initial || appended || anchorMissing)
    ) {
      if (stickToEnd.current) scroller.scrollTop = scroller.scrollHeight;
      else if (appended) setJump(true);
    }
    tail.current = lastRead;
  }, [
    anchor,
    anchorFound,
    anchorMissing,
    first?.id,
    lastRead,
    history.isFetchingPreviousPage,
  ]);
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
        title={t("chat.unavailable")}
        detail={t("timeline.theCurrentAccountNoLongerHasAccess")}
      />
    );
  return (
    <section className="discussion-thread" aria-label={title}>
      <WorkBar
        title={
          <span className="thread-title">
            {isDm(channel.kind) && (
              <span className="thread-avatar">
                <Avatar name={identity.name} />
                {(identity.presence === "online" ||
                  identity.presence === "busy") && (
                  <i className="presence-dot presence-dot--online" />
                )}
              </span>
            )}
            {channel.kind === "private" && <Icon name="lock" />}
            <strong>
              {title}
              {channel.archived_at && t("common.archivedSuffix")}
            </strong>
            {channel.topic && (
              <small title={channel.topic}>{channel.topic}</small>
            )}
          </span>
        }
      >
        {unread && lastRead !== undefined && (
          <Button
            size="sm"
            variant="quiet"
            disabled={action.pending}
            title={t("chat.markRead")}
            aria-label={t("chat.markRead")}
            icon={<Icon name="check" />}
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
          />
        )}
        {(manager || (channel.kind === "dm" && canSend)) && (
          <ActionMenu label={t("common.moreActions")}>
            {manager && (
              <Button variant="quiet" onClick={() => setSettings(true)}>
                {t("chat.settings")}
              </Button>
            )}
            {channel.kind === "dm" && canSend && (
              <Button variant="quiet" onClick={() => setDmProject(true)}>
                {t("timeline.agentDmProject")}
              </Button>
            )}
            <Button variant="quiet" onClick={() => setNewContext(true)}>
              {t("chat.resetContext")}
            </Button>
          </ActionMenu>
        )}
      </WorkBar>
      {dmProject && channel.kind === "dm" && canSend && (
        <Dialog
          open
          title={t("timeline.agentDmProject")}
          close={() => setDmProject(false)}
        >
          <ProjectPicker
            scope={path}
            label={t("timeline.agentDmProject")}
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
        </Dialog>
      )}
      <div
        className="discussion-history"
        ref={viewport}
        onScroll={(event) => {
          const node = event.currentTarget;
          stickToEnd.current =
            node.scrollHeight - node.scrollTop - node.clientHeight < 42;
          if (stickToEnd.current) setJump(false);
        }}
      >
        <div className="discussion-history-inner">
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
          {history.isPending && <SurfaceSkeleton kind="timeline" />}
          {history.isSuccess && !entries.length && (
            <EmptyState title={t("chat.noMessages")} detail="" />
          )}
          <RefreshCue
            active={
              !!entries.length &&
              history.isFetching &&
              !history.isFetchingNextPage
            }
          />
          {anchorMissing && (
            <p className="muted" role="status">
              {t("chat.messageNotFound")}
            </p>
          )}
          {history.hasPreviousPage && (
            <Button disabled={history.isFetching} onClick={loadEarlier}>
              {t("chat.olderMessages")}
            </Button>
          )}
          <ol className="discussion-messages">
            {entries.map((entry, index) => {
              const previous = entries[index - 1];
              const date = day(entry.created_at);
              const newDay = !previous || date !== day(previous.created_at);
              const continued =
                !!previous &&
                !newDay &&
                !previous.deleted_at &&
                !entry.deleted_at &&
                previous.entry_kind === "message" &&
                (entry.author_account_id ?? entry.author_principal_id) ===
                  (previous.author_account_id ??
                    previous.author_principal_id) &&
                Date.parse(entry.created_at) - Date.parse(previous.created_at) <
                  300_000;
              return (
                <Fragment key={entry.id}>
                  {newDay && (
                    <li className="discussion-context discussion-day">
                      <time dateTime={entry.created_at}>{date}</time>
                    </li>
                  )}
                  {entry.entry_kind === "context_divider" ? (
                    <li
                      key={entry.id}
                      className="discussion-context"
                      id={`message-${entry.id}`}
                    >
                      <span>{t("chat.resetContext")}</span>
                      <time className="meta" dateTime={entry.created_at}>
                        {formatDate(locale, entry.created_at, {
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
                      continued={continued}
                      cardLink={cardLink}
                      people={people}
                      account={account}
                      workspace={workspace}
                      canWrite={canWrite}
                      canSend={canSend}
                      attachmentsEnabled={attachmentsEnabled}
                      privateSource={channel.kind !== "public"}
                      selected={search.get("message") === entry.id}
                      onError={onError}
                    />
                  )}
                </Fragment>
              );
            })}
          </ol>
          {channel.agent_activities.length > 0 && (
            <ul className="collab-list" aria-label={t("chat.agentActivity")}>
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
        </div>
      </div>
      <div className="discussion-compose-area">
        {jump && (
          <Button
            variant="secondary"
            size="sm"
            className="timeline-jump"
            onClick={jumpToLatest}
          >
            {t("chat.jumpLatest")} ↓
          </Button>
        )}
        {canSend ? (
          <Compose
            path={path}
            channel={channel}
            account={account}
            people={people}
            canWrite={canWrite}
            attachmentsEnabled={attachmentsEnabled}
            onSent={async () => {
              jumpToLatest();
              if (lastRead !== undefined && !history.isFetching)
                await history.fetchNextPage({ cancelRefetch: false });
            }}
            onError={onError}
          />
        ) : (
          <aside className="notice">{t("chat.readOnly")}</aside>
        )}
      </div>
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
        title={t("chat.resetContext")}
        dismissible={!action.pending}
      >
        <p>{t("chat.resetWarning")}</p>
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
          {t("chat.resetContext")}
        </Button>
      </Dialog>
    </section>
  );
}
