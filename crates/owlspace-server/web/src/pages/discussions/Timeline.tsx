import { Tooltip } from "../../components/ui/Tooltip";
import { codeLabel } from "../../i18n/labels";
import { historyEntries } from "../../api/channel-history";
import { channelHistoryOptions } from "../../api/discussion-queries";
import { WorkBar } from "../../shell/WorkBar";
import { useWorkspaceProjection } from "../../shell/WorkspaceProjection";
import { ActionMenu } from "../../components/ui/ActionMenu";
import { discussionIdentity } from "../../api/discussion-identity";
import { formatDate } from "../../i18n/locale";
import { useLocale } from "../../i18n/provider";
import { SurfaceSkeleton } from "../../components/ui/Loading";
import { useInfiniteQuery } from "@tanstack/react-query";
import {
  Fragment,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { useSearchParams } from "react-router";
import type { People } from "../../api/boards";
import {
  channelApi,
  isDm,
  refreshDiscussions,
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
import type { PromoteOrg } from "../../api/space-files-model";
import { accessLost, readable } from "../../api/workspace";
import { GuardPaused } from "../../components/LoopGuard";
import {
  isProjectFailure,
  ProjectFailure,
} from "../../components/ProjectFailure";
import { ProjectPicker } from "../../components/ProjectPicker";
import { formatBytes } from "../../api/format";
import {
  AgentBadge,
  AttachmentChips,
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
import {
  useComposerFormattingDefault,
  useDiscussionFormatting,
} from "./Formatting";
import { MessageGuide } from "./DiscussionGuides";
import { MessageRow, ReplyPreview } from "./Message";
import { AgentLabel } from "../../components/AgentLabel";
import { agentRuntimeIcon } from "../fleet/Runtime";
import { useChannelComposer, type Mention } from "./useChannelComposer";
import { ChannelSettings } from "./Settings";
import { isMessageEndVisible, useReadCursor } from "./useReadCursor";

type Snapshot = Schema<"ChannelSnapshot">;

function Compose({
  submission,
  channel,
  title,
  account,
  people,
  canWrite,
  attachmentsEnabled,
  onSent,
}: {
  submission: ReturnType<typeof useChannelComposer>;
  channel: Snapshot;
  title: string;
  account: string;
  people: People;
  canWrite: boolean;
  attachmentsEnabled: boolean;
  onSent: () => Promise<unknown>;
}) {
  const { locale, t } = useLocale();
  const {
    action,
    draft,
    setDraft,
    mentions,
    setMentions,
    replyId,
    setReplyId,
    reply,
    file,
    setFile,
    invalidReply,
    blocked,
    send,
    uncertain,
    locked,
  } = submission;
  const responder = people.agents.find(
    (agent) => agent.agent_id === channel.default_response_agent_id,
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
            avatarUrl: person.avatar_url,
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
                harness: agent.observed_runtime_state?.effective.harness,
              }))),
      ]
    : [];
  const defaultFormatting = useComposerFormattingDefault();
  const formatting = useDiscussionFormatting(
    draft,
    setDraft,
    locked,
    defaultFormatting,
  );
  const input = formatting.textarea.ref;
  useEffect(() => {
    if (replyId) input.current?.focus();
  }, [replyId, input]);
  return (
    <Composer
      variant="chat"
      label={t("chat.message")}
      textarea={{
        ...formatting.textarea,
        value: draft,
        maxLength: 16384,
        onKeyDown: (event) => {
          if (
            formatting.onKeyDown(event) ||
            event.key !== "Enter" ||
            event.shiftKey
          )
            return;
          event.preventDefault();
          if (!locked && (draft.trim() || file))
            event.currentTarget.form?.requestSubmit();
        },
        disabled: locked,
        placeholder: t("timeline.messageTo", { recipient: title }),
        onChange: ({ currentTarget }) => setDraft(currentTarget.value),
      }}
      onSubmit={() => void send(onSent)}
      submit={
        action.pending
          ? t("chat.sending")
          : uncertain
            ? t("chat.retrySend")
            : t("chat.send")
      }
      submitDisabled={blocked}
      busy={action.pending}
      attachments={
        (file || mentions.length > 0) && (
          <>
            {file && (
              <AttachmentChips
                disabled={locked}
                attachments={[
                  {
                    key: file.name,
                    name: file.name,
                    detail: formatBytes(file.size, locale),
                    remove: () => setFile(null),
                  },
                ]}
              />
            )}
            {mentions.length > 0 && (
              <div className="picker-chips" aria-label={t("chat.mentions")}>
                {mentions.map((mention) => (
                  <button
                    className="picker-chip"
                    key={`${mention.kind}:${mention.id}`}
                    type="button"
                    disabled={locked}
                    aria-label={t("chat.removeMention", {
                      name:
                        mention.kind === "agent"
                          ? t("identity.agentName", { name: mention.label })
                          : mention.label,
                    })}
                    onClick={() =>
                      setMentions((items) =>
                        items.filter(({ id }) => id !== mention.id),
                      )
                    }
                  >
                    <span>
                      @<bdi>{mention.label}</bdi>
                    </span>
                    {mention.kind === "agent" && <AgentLabel />}
                    <Icon name="close" />
                  </button>
                ))}
              </div>
            )}
          </>
        )
      }
      formatting={
        <>
          {replyId && (
            <div className="message-reply composer-reply" role="status">
              <Icon name="reply" />
              {invalidReply ? (
                <span className="reply-unavailable">
                  {t(
                    locked
                      ? "message.replyOriginalUnavailable"
                      : "message.replyUnavailable",
                  )}
                </span>
              ) : (
                <ReplyPreview parent={reply} people={people} />
              )}
              <Button
                variant="quiet"
                className="discussion-editor-button"
                icon={<Icon name="close" />}
                aria-label={t("message.cancelReply")}
                disabled={locked}
                onClick={() => {
                  setReplyId(undefined);
                  input.current?.focus();
                }}
              />
            </div>
          )}
          {formatting.tools}
        </>
      }
      tools={
        <>
          {canWrite && attachmentsEnabled && (
            <InlineFileTrigger
              disabled={locked}
              multiple={false}
              onFiles={([next]) => setFile(next ?? null)}
            />
          )}
          {formatting.toggle}
          <MentionPicker
            disabled={locked}
            options={options
              .filter((option) => !mentions.some(({ id }) => id === option.id))
              .map((option) => ({
                value: option.id,
                label:
                  option.kind === "agent"
                    ? t("identity.agentName", { name: option.label })
                    : option.label,
                presentation: <bdi>{option.label}</bdi>,
                description:
                  option.kind === "agent" ? (
                    <AgentLabel />
                  ) : (
                    t("chat.authorMember")
                  ),
                icon:
                  option.kind === "agent" ? (
                    <AgentBadge
                      name={option.label}
                      status={option.presence ?? "unknown"}
                      {...agentRuntimeIcon(option.harness)}
                    />
                  ) : (
                    <Avatar name={option.label} src={option.avatarUrl} />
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
              formatting.textarea.ref.current?.focus();
            }}
          />
        </>
      }
    >
      {channel.default_response_agent_id &&
        !replyId &&
        !mentions.length &&
        people.agentsReady && (
          <small className="muted responder-hint">
            {canWrite && responder?.response_eligible
              ? t("chat.autoResponse", {
                  name: t("identity.agentName", { name: responder.name }),
                })
              : t("chat.noAutoResponse")}
          </small>
        )}
      {canWrite && !attachmentsEnabled && (
        <small className="muted">{t("files.notConfigured")}</small>
      )}
      {uncertain ? (
        <p className="muted" role="status">
          {t("timeline.deliveryUnconfirmed")}
        </p>
      ) : (
        <ErrorState error={action.error} />
      )}
    </Composer>
  );
}

function AgentActivity({
  activity,
  path,
  project,
  people,
  canRetry,
  onError,
}: {
  activity: Schema<"ChannelAgentActivity">;
  path: DiscussionPath;
  project: string | null | undefined;
  people: People;
  canRetry: boolean;
  onError: (_error: unknown) => void;
}) {
  const { t } = useLocale();
  const action = useAction();
  const request = useRef<string | undefined>(undefined);
  const agent = people.agents.find(
    (entry) => entry.agent_id === activity.agent_id,
  );
  const name = agent?.name ?? t("discussions.agent");
  const reason = activity.intervention_reason ?? activity.reason;
  const skipped = reason?.startsWith("business_skip_");
  return (
    <li className="collab-item">
      <div className="row collab-wrap spread">
        <div className="row collab-wrap">
          <strong>
            <bdi>{name}</bdi>
          </strong>
          <AgentLabel />
          <Pill>
            {activity.intervention_reason
              ? codeLabel(t, activity.intervention_reason)
              : activity.status === "thinking"
                ? t("timeline.thinking")
                : skipped
                  ? codeLabel(t, "business_skip")
                  : t("timeline.failed")}
          </Pill>
          {activity.status === "failed" &&
            reason &&
            !activity.intervention_reason &&
            (isProjectFailure(reason) ? (
              <ProjectFailure
                scope={path}
                reason={reason}
                project={project}
                machine={agent?.machine_id}
              />
            ) : (
              <span>{codeLabel(t, reason)}</span>
            ))}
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

function showLatest(scroller: HTMLElement, messageId: string) {
  scroller.scrollTop = scroller.scrollHeight;
  const message = document.getElementById(messageId);
  if (message && !isMessageEndVisible(scroller, message))
    message.scrollIntoView({ block: "end" });
}

export function Timeline({
  path,
  org,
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
  leadingTitle,
  directoryAction,
  onError,
}: {
  path: DiscussionPath;
  org: PromoteOrg;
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
  leadingTitle?: ReactNode;
  directoryAction?: ReactNode;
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
  const history = useInfiniteQuery({
    ...channelHistoryOptions(path, generation),
    refetchOnMount: "always",
  });
  const pages = readable(history)?.pages ?? [];
  const entries = historyEntries(pages);
  const messages = new Map(entries.map((entry) => [entry.id, entry]));
  const submission = useChannelComposer(
    path,
    account,
    canSend,
    channel.thread_epoch,
    messages,
    onError,
  );
  const first = entries[0];
  const lastEntry = entries.at(-1)?.seq;
  const lastReadable = entries.findLast(
    (entry) => entry.entry_kind === "message" && !entry.deleted_at,
  );
  const lastMessageId = lastReadable ? `message-${lastReadable.id}` : "";
  const viewport = useRef<HTMLDivElement>(null);
  const observedScrollTop = useRef(0);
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
  const waitingForHistory =
    history.isPending ||
    (!entries.length && !history.isFetchedAfterMount && history.isFetching);
  const tailSettled =
    history.isFetchedAfterMount &&
    !history.isFetching &&
    !history.error &&
    !hasNewer;
  const anchorMissing =
    !!anchor &&
    !anchorFound &&
    history.isSuccess &&
    !history.isFetching &&
    (!history.hasPreviousPage || seekPages >= 10);
  const [jump, setJump] = useState(false);
  const [browsingHistory, setBrowsingHistory] = useState(false);
  const { interruptedAt } = useWorkspaceProjection();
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
    setBrowsingHistory(true);
    const item = first && document.getElementById(`message-${first.id}`);
    if (item) {
      stickToEnd.current = false;
      prependAnchor.current = {
        id: item.id,
        top: item.getBoundingClientRect().top,
      };
    }
    void fetchPreviousPage({ cancelRefetch: false });
  }
  function jumpToLatest() {
    const scroller = viewport.current;
    if (!scroller) return;
    showLatest(scroller, lastMessageId);
    observedScrollTop.current = scroller.scrollTop;
    stickToEnd.current = true;
    setBrowsingHistory(false);
    setJump(false);
  }
  useLayoutEffect(() => {
    const scroller = viewport.current;
    if (!scroller) return;
    const initial = tail.current === undefined;
    const appended = lastEntry !== undefined && lastEntry > (tail.current ?? 0);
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
    } else if (
      anchorFound &&
      tailSettled &&
      followedAnchor.current !== anchor
    ) {
      // A cached tail can become history when the first fresh page arrives.
      const latest = anchor === lastReadable?.id;
      if (latest) showLatest(scroller, lastMessageId);
      else
        document
          .getElementById(`message-${anchor}`)
          ?.scrollIntoView({ block: "center" });
      followedAnchor.current = anchor;
      stickToEnd.current = latest;
      setBrowsingHistory(!latest);
      setJump(false);
    } else if (
      (!anchor || anchorMissing || followedAnchor.current === anchor) &&
      (initial || appended || anchorMissing)
    ) {
      if (stickToEnd.current) showLatest(scroller, lastMessageId);
      else if (appended) setJump(true);
    }
    // Scroll events arrive after layout. Remember the final browser position so
    // clamped deep links and restored anchors do not count as scrolling back.
    observedScrollTop.current = scroller.scrollTop;
    tail.current = lastEntry;
  }, [
    anchor,
    anchorFound,
    anchorMissing,
    first?.id,
    lastEntry,
    lastMessageId,
    lastReadable?.id,
    tailSettled,
    history.isFetchingPreviousPage,
  ]);
  const readCursor = useReadCursor({
    path,
    account,
    viewport,
    candidate: unread ? lastReadable : undefined,
    requestedAt: pages.at(-1)?.requestedAt ?? 0,
    interruptedAt,
    followLatest:
      !browsingHistory &&
      tailSettled &&
      (!anchor || anchorFound || anchorMissing),
    refreshTime: history.dataUpdatedAt,
    onError,
  });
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
        icon="chat"
        title={t("chat.unavailable")}
        detail={t("timeline.theCurrentAccountNoLongerHasAccess")}
      />
    );
  return (
    <section
      className="discussion-thread"
      aria-label={
        channel.kind === "dm" ? t("identity.agentName", { name: title }) : title
      }
    >
      <WorkBar
        title={
          <span className="thread-title">
            {leadingTitle}
            {channel.kind === "dm" ? (
              <AgentBadge
                name={identity.name}
                status={identity.presence}
                {...agentRuntimeIcon(identity.harness)}
              />
            ) : (
              channel.kind === "human_dm" && (
                <span className="thread-avatar">
                  <Avatar name={identity.name} src={identity.avatarUrl} />
                  <i
                    className={`presence-dot presence-dot--${identity.presence}`}
                    role="img"
                    aria-label={codeLabel(t, identity.presence)}
                  />
                </span>
              )
            )}
            {channel.kind === "private" && <Icon name="lock" />}
            <strong>
              {title}
              {channel.archived_at && t("common.archivedSuffix")}
            </strong>
            {channel.kind === "dm" && <AgentLabel />}
            {channel.topic && (
              <Tooltip text={channel.topic}>
                <small tabIndex={0}>{channel.topic}</small>
              </Tooltip>
            )}
          </span>
        }
      >
        {unread && lastReadable && (
          <Button
            size="sm"
            variant="quiet"
            disabled={readCursor.pending}
            tooltip={t("chat.markRead")}
            aria-label={t("chat.markRead")}
            icon={<Icon name="check" />}
            onClick={readCursor.markRead}
          />
        )}
        {directoryAction}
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
              try {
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
              } finally {
                await refreshDiscussions(path);
              }
            }}
          />
        </Dialog>
      )}
      <div
        className="discussion-history"
        ref={viewport}
        tabIndex={0}
        onScroll={(event) => {
          const scroller = event.currentTarget;
          const top = scroller.scrollTop;
          const previous = observedScrollTop.current;
          if (top === previous) return;
          observedScrollTop.current = top;
          const remaining = scroller.scrollHeight - top - scroller.clientHeight;
          const last = document.getElementById(lastMessageId);
          const returned =
            browsingHistory &&
            top > previous &&
            (remaining <= 1 || (last && isMessageEndVisible(scroller, last)));
          if (returned) setBrowsingHistory(false);
          stickToEnd.current =
            (!browsingHistory || !!returned) && remaining < 42;
          if (returned || stickToEnd.current) setJump(false);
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
          <ErrorState
            error={action.error ?? history.error ?? readCursor.error}
            {...(history.error
              ? { again: () => void history.refetch() }
              : readCursor.error
                ? { again: readCursor.markRead }
                : {})}
          />
          {waitingForHistory && <SurfaceSkeleton kind="timeline" />}
          {history.isSuccess &&
            !waitingForHistory &&
            !anchor &&
            !hasNewer &&
            !entries.length && (
              <EmptyState
                illustration={<MessageGuide />}
                title={t(canSend ? "chat.firstMessage" : "chat.noMessages")}
              />
            )}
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
                      org={org}
                      entry={entry}
                      parent={
                        entry.reply_to_message_id
                          ? messages.get(entry.reply_to_message_id)
                          : undefined
                      }
                      reply={
                        canSend &&
                        !isDm(channel.kind) &&
                        entry.thread_epoch === channel.thread_epoch &&
                        !submission.locked
                          ? () => submission.setReplyId(entry.id)
                          : undefined
                      }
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
                  project={channel.project_id}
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
        {(jump || browsingHistory) && (
          <Button
            variant="secondary"
            size="sm"
            className="timeline-jump"
            onClick={jumpToLatest}
          >
            {t("chat.jumpLatest")} ↓
          </Button>
        )}
        <div className="discussion-compose-gutter">
          {canSend ? (
            <Compose
              submission={submission}
              channel={channel}
              title={title}
              account={account}
              people={people}
              canWrite={canWrite}
              attachmentsEnabled={attachmentsEnabled}
              onSent={async () => {
                jumpToLatest();
                if (lastEntry !== undefined && !history.isFetching)
                  await history.fetchNextPage({ cancelRefetch: false });
              }}
            />
          ) : (
            <aside className="notice">{t("chat.readOnly")}</aside>
          )}
        </div>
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
