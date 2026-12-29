import { useQuery } from "@tanstack/react-query";
import { Tooltip } from "../../components/ui/Tooltip";
import { codeLabel } from "../../i18n/labels";
import { acknowledgedHistory } from "../../api/channel-history";
import { canReplay } from "../../api/channel-outbox";
import { WorkBar } from "../../shell/WorkBar";
import { useWorkspaceProjection } from "../../shell/WorkspaceProjection";
import { ActionMenu } from "../../components/ui/ActionMenu";
import { discussionIdentity } from "../../api/discussion-identity";
import { formatDate } from "../../i18n/locale";
import { useLocale } from "../../i18n/provider";
import { SurfaceSkeleton } from "../../components/ui/Loading";
import {
  Fragment,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { useLocation, useNavigate, useSearchParams } from "react-router";
import type { People } from "../../api/boards";
import {
  channelApi,
  isDm,
  refreshDiscussions,
  setDmVisibility,
  type DiscussionPath,
} from "../../api/discussions";
import {
  api,
  ensureOk,
  required,
  useScopeGeneration,
  useCapabilities,
  type Schema,
} from "../../api/session";
import { projectsOptions } from "../../api/projects";
import type { PromoteOrg } from "../../api/space-files-model";
import { accessLost, readable } from "../../api/workspace";
import { GuardPaused } from "../../components/LoopGuard";
import { ProjectPicker } from "../../components/ProjectPicker";
import { formatBytes } from "../../api/format";
import {
  AgentBadge,
  AttachmentChips,
  Avatar,
  Composer,
  InlineFileTrigger,
  Icon,
  Button,
  Dialog,
  EmptyState,
  ErrorState,
} from "../../components/ui";
import { useAction } from "../../components/ui/action";
import { useDiscussionFormatting } from "./Formatting";
import { MessageGuide } from "./DiscussionGuides";
import { MessageRow, ReplyPreview } from "./Message";
import { AgentActivity } from "./AgentActivity";
import { AgentLabel } from "../../components/AgentLabel";
import { agentRuntimeIcon } from "../fleet/Runtime";
import { useChannelComposer } from "./useChannelComposer";
import {
  useComposerMentions,
  type MentionChoice,
} from "../../components/ui/ComposerMentions";
import { FirstDmProject } from "./FirstDmProject";
import { ChannelSettings } from "./Settings";
import { useReadCursor } from "./useReadCursor";
import { useChannelHistory } from "./useChannelHistory";
import {
  useTimelinePosition,
  useTimelineViewport,
} from "./useTimelineViewport";

type Snapshot = Schema<"ChannelSnapshot">;

function Compose({
  submission,
  channel,
  title,
  account,
  people,
  canWrite,
  attachmentsEnabled,
}: {
  submission: ReturnType<typeof useChannelComposer>;
  channel: Snapshot;
  title: string;
  account: string;
  people: People;
  canWrite: boolean;
  attachmentsEnabled: boolean;
}) {
  const { locale, t } = useLocale();
  const {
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
  } = submission;
  const responder = people.agents.find(
    (agent) => agent.agent_id === channel.default_response_agent_id,
  );
  const choices: MentionChoice[] =
    channel.kind !== "human_dm"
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
            .map((person): MentionChoice => ({
              id: person.account_id,
              label: person.display_name,
              kind: "human",
              icon: (
                <Avatar name={person.display_name} src={person.avatar_url} />
              ),
            })),
          ...(canWrite
            ? people.agents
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
                .map((agent): MentionChoice => ({
                  id: agent.agent_id,
                  label: agent.name,
                  kind: "agent",
                  icon: (
                    <AgentBadge
                      name={agent.name}
                      status={agent.presence}
                      {...agentRuntimeIcon(
                        agent.observed_runtime_state?.effective.harness,
                      )}
                    />
                  ),
                }))
            : []),
        ]
      : [];
  const formatting = useDiscussionFormatting(
    draft,
    (next) => mention.edit(next),
    false,
  );
  const input = formatting.textarea.ref;
  const { state } = useLocation();
  const mention = useComposerMentions({
    field: input,
    value: draft,
    change: setDraft,
    selected: mentions,
    select: setMentions,
    choices,
    disabled: false,
  });
  useEffect(() => {
    if (replyId || state?.focusComposer === true) input.current?.focus();
  }, [replyId, input, state]);
  return (
    <Composer
      variant="chat"
      label={t("chat.message")}
      mentionPopup={mention.popup}
      textarea={{
        ...formatting.textarea,
        ...mention.textarea,
        value: draft,
        maxLength: 16384,
        onKeyDown: (event) => {
          if (
            mention.onKeyDown(event) ||
            formatting.onKeyDown(event) ||
            event.key !== "Enter" ||
            event.shiftKey
          )
            return;
          event.preventDefault();
          if (!blocked) event.currentTarget.form?.requestSubmit();
        },
        placeholder: t("timeline.messageTo", { recipient: title }),
      }}
      onSubmit={() => {
        mention.close();
        send();
      }}
      submit={t("chat.send")}
      submitDisabled={blocked}
      attachments={
        (file || mentions.length > 0) && (
          <>
            {file && (
              <AttachmentChips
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
            {mention.chips}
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
                  {t("message.replyUnavailable")}
                </span>
              ) : (
                <ReplyPreview parent={reply} people={people} />
              )}
              <Button
                variant="quiet"
                className="discussion-editor-button"
                icon={<Icon name="close" />}
                aria-label={t("message.cancelReply")}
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
              multiple={false}
              onFiles={([next]) => setFile(next ?? null)}
            />
          )}
          {channel.kind !== "human_dm" && mention.button}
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
    </Composer>
  );
}

function PendingMessages({
  submission,
  canSend,
}: {
  submission: ReturnType<typeof useChannelComposer>;
  canSend: boolean;
}) {
  const { t } = useLocale();
  return submission.entries.map((entry) => (
    <li
      key={entry.key}
      className="message-submission"
      data-failed={entry.failure ? true : undefined}
    >
      <p className="message-submission-body">
        <bdi>{entry.body.body}</bdi>
      </p>
      {entry.file && (
        <small>
          <bdi>{entry.file.name}</bdi>
        </small>
      )}
      {entry.failure ? (
        <>
          {entry.failure.uncertain ? (
            <small role="status">{t("timeline.deliveryUnconfirmed")}</small>
          ) : (
            <ErrorState error={entry.failure.error} />
          )}
          <div className="row operation-wrap">
            {entry.failure.uncertain ? (
              <Button
                size="sm"
                variant="secondary"
                disabled={!canSend || !canReplay(entry)}
                onClick={() => submission.retry(entry)}
              >
                {t("chat.retrySend")}
              </Button>
            ) : (
              <Button
                size="sm"
                variant="secondary"
                disabled={!canSend || !submission.emptyDraft}
                onClick={() => submission.restore(entry)}
              >
                {t("timeline.editSubmission")}
              </Button>
            )}
            <Button
              size="sm"
              variant="quiet"
              onClick={() => submission.dismiss(entry)}
            >
              {t("timeline.dismissSubmission")}
            </Button>
          </div>
        </>
      ) : (
        <small className="muted" role="status">
          {t(
            entry.sending
              ? entry.file
                ? "timeline.uploadingMessage"
                : "chat.sending"
              : "timeline.queuedMessage",
          )}
        </small>
      )}
    </li>
  ));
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
  dmVisibility,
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
  dmVisibility?:
    { throughSeq: number; hidden: boolean; returnTo: string } | undefined;
  onError: (_error: unknown) => void;
}) {
  const { locale, t } = useLocale();
  const attachmentsEnabled =
    useCapabilities(true).data?.space_files_enabled === true;
  const [settings, setSettings] = useState(false);
  const [newContext, setNewContext] = useState(false);
  const action = useAction();
  const [search, setSearch] = useSearchParams();
  const navigate = useNavigate();
  const { key: locationKey } = useLocation();
  const hideDm = useAction();
  const currentRoute = useRef<string | null>(null);
  useLayoutEffect(() => {
    currentRoute.current = locationKey;
    return () => {
      currentRoute.current = null;
    };
  }, [locationKey]);
  const effectiveProjectId = channel.effective_project_id ?? channel.project_id;
  const projects = useQuery({
    ...projectsOptions(path),
    enabled: channel.kind === "dm" && !!effectiveProjectId,
  });
  const projectLabel =
    readable(projects)?.projects.find(
      ({ project_id }) => project_id === effectiveProjectId,
    )?.name ??
    (effectiveProjectId
      ? t("timeline.agentDmProject")
      : t("discussions.noDmProject"));
  const mayToggleDm = Boolean(dmVisibility && !channel.dm_agent_removed);
  const toggleDmVisibility = () =>
    mayToggleDm &&
    dmVisibility &&
    void hideDm.run(async () => {
      const route = currentRoute.current;
      const hidden = !dmVisibility.hidden;
      await setDmVisibility(
        path,
        account,
        hidden
          ? { hidden: true, through_seq: dmVisibility.throughSeq }
          : { hidden: false },
      );
      if (hidden && route && currentRoute.current === route)
        void navigate(dmVisibility.returnTo);
    });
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
  const view = useTimelineViewport();
  const messageId = search.get("message");
  const history = useChannelHistory(
    path,
    generation,
    messageId,
    view.visible,
    onError,
  );
  const historyRows = history.rows;
  const loadedMessages = new Map(historyRows.map((entry) => [entry.id, entry]));
  const submission = useChannelComposer(
    path,
    account,
    canSend,
    channel.thread_epoch,
    loadedMessages,
    generation,
    history.tail.data?.messages,
  );
  const latestSeq = history.tail.data?.messages.at(-1)?.seq;
  const entries = acknowledgedHistory(
    historyRows,
    history.selected
      ? []
      : (submission.acknowledged ?? []).filter(
          ({ id, seq }) =>
            loadedMessages.has(id) ||
            (history.tail.data !== undefined && seq === (latestSeq ?? 0) + 1),
        ),
  );
  const messages = new Map(entries.map((entry) => [entry.id, entry]));
  const lastReadable = historyRows.findLast(
    (entry) => entry.entry_kind === "message" && !entry.deleted_at,
  );
  const lastId = submission.entries.length
    ? ""
    : `message-${entries.at(-1)?.id ?? ""}`;
  const { interruptedAt } = useWorkspaceProjection();
  const [dmProject, setDmProject] = useState(false);
  const identity = discussionIdentity(channel, account, people, t);
  const day = (at: string) => formatDate(locale, at, { dateStyle: "full" });
  const ready = history.selected ? history.selectedReady : !!history.tail.data;
  const selected = history.selected;
  const positioned =
    selected &&
    ("id" in selected
      ? selected.id
      : historyRows.find(({ seq }) => seq === selected.seq)?.id);
  const handleScroll = useTimelinePosition(view, {
    position: positioned ? `message-${positioned}` : undefined,
    ready,
    lastId,
    lastReadableId: lastReadable ? `message-${lastReadable.id}` : undefined,
    serverTailSeq: latestSeq,
    hasEarlier: history.hasEarlier,
    firstSeq: historyRows[0]?.seq,
    autoEarlier: !history.earlierPending && !history.earlierError,
    onEarlier: () => void history.loadEarlier(),
  });
  const waitingForHistory = !ready && !history.error;
  const [showLoading, setShowLoading] = useState(false);
  useEffect(() => {
    if (!waitingForHistory) return;
    const timer = window.setTimeout(() => setShowLoading(true), 150);
    return () => {
      window.clearTimeout(timer);
      setShowLoading(false);
    };
  }, [waitingForHistory]);
  const firstUnread = history.tail.data?.first_unread_seq;
  const [unreadBoundary, setUnreadBoundary] = useState<number>();
  useLayoutEffect(() => {
    if (unread && firstUnread != null) setUnreadBoundary(firstUnread);
  }, [firstUnread, unread]);
  const reviewedTail = history.revisionFor(lastReadable?.seq);
  const readCursor = useReadCursor({
    path,
    account,
    viewport: view.viewport,
    candidate: unread ? lastReadable : undefined,
    requestedAt: Math.min(
      history.tail.data?.requestedAt ?? 0,
      reviewedTail?.data?.requestedAt ?? 0,
    ),
    interruptedAt,
    followLatest:
      view.mode === "followLatest" &&
      history.tailFresh &&
      !!reviewedTail?.data &&
      !reviewedTail.isFetching &&
      !reviewedTail.error,
    refreshTime: Math.max(
      history.tail.dataUpdatedAt,
      reviewedTail?.dataUpdatedAt ?? 0,
    ),
    refreshTail: (options) =>
      history.refreshVisibleTail(options, lastReadable?.seq),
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
          <span
            className="thread-title"
            data-dm={isDm(channel.kind) || undefined}
          >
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
            {channel.dm_agent_removed && (
              <small>{t("discussions.removedAgent")}</small>
            )}
            {channel.topic && (
              <Tooltip text={channel.topic}>
                <small tabIndex={0}>{channel.topic}</small>
              </Tooltip>
            )}
          </span>
        }
      >
        {channel.kind === "dm" && canSend && (
          <Button
            size="sm"
            className="thread-project-pill"
            title={projectLabel}
            aria-label={projectLabel}
            icon={<Icon name="folder" />}
            onClick={() => setDmProject(true)}
          >
            <bdi>{projectLabel}</bdi>
          </Button>
        )}
        {!isDm(channel.kind) && unread && lastReadable && (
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
        {(manager ||
          (channel.kind === "dm" && canSend) ||
          mayToggleDm ||
          (isDm(channel.kind) && unread && lastReadable)) && (
          <ActionMenu label={t("common.moreActions")}>
            {manager && (
              <Button variant="quiet" onClick={() => setSettings(true)}>
                {t("chat.settings")}
              </Button>
            )}
            {isDm(channel.kind) && unread && lastReadable && (
              <Button
                variant="quiet"
                disabled={readCursor.pending}
                onClick={readCursor.markRead}
              >
                {t("chat.markRead")}
              </Button>
            )}
            {(manager || (channel.kind === "dm" && canSend)) && (
              <Button variant="quiet" onClick={() => setNewContext(true)}>
                {t("chat.resetContext")}
              </Button>
            )}
            {mayToggleDm && (
              <Button
                variant="quiet"
                disabled={hideDm.pending}
                onClick={toggleDmVisibility}
              >
                {dmVisibility?.hidden
                  ? t("discussions.showDm")
                  : t("discussions.hideDm", { name: identity.name })}
              </Button>
            )}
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
            dmInheritance={
              effectiveProjectId &&
              (channel.project_source === "agent" ||
                channel.project_source === "workspace")
                ? { id: effectiveProjectId, source: channel.project_source }
                : null
            }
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
      {!selected &&
        unreadBoundary != null &&
        (historyRows[0]?.seq ?? 0) > unreadBoundary && (
          <div className="timeline-first-unread">
            <Button
              size="sm"
              variant="quiet"
              onClick={() => {
                view.setMode("seeking");
                history.seekUnread(unreadBoundary);
              }}
            >
              {t("chat.firstUnread")}
            </Button>
          </div>
        )}
      {channel.kind === "dm" &&
        canWrite &&
        canSend &&
        !effectiveProjectId &&
        channel.thread_epoch === 1 &&
        !!history.tail.data &&
        entries.length === 0 &&
        submission.entries.length === 0 && (
          <FirstDmProject
            key={path.channel}
            path={path}
            agent={channel.dm_agent_id}
            people={people}
            generation={generation}
            visible={!selected && history.tailFresh}
          />
        )}
      <div
        className="discussion-history"
        ref={view.viewport}
        tabIndex={0}
        aria-busy={waitingForHistory || undefined}
        onScroll={(event) => handleScroll(event.currentTarget, !!selected)}
      >
        <div className="discussion-history-inner" ref={view.inner}>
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
            error={
              hideDm.error ?? action.error ?? history.error ?? readCursor.error
            }
            {...(history.error
              ? { again: () => void history.retry() }
              : readCursor.error
                ? { again: readCursor.markRead }
                : {})}
          />
          {waitingForHistory && showLoading && (
            <SurfaceSkeleton kind="timeline" />
          )}
          {ready &&
            !waitingForHistory &&
            !selected &&
            !entries.length &&
            !submission.entries.length && (
              <EmptyState
                illustration={<MessageGuide />}
                title={t(canSend ? "chat.firstMessage" : "chat.noMessages")}
              />
            )}
          {history.missing && (
            <p className="muted" role="status">
              {t("chat.messageNotFound")}
            </p>
          )}
          {history.hasEarlier && (
            <div ref={view.sentinel} className="timeline-earlier">
              <Button
                disabled={history.earlierPending}
                onClick={() => void history.loadEarlier()}
              >
                {t("chat.olderMessages")}
              </Button>
              <ErrorState error={history.earlierError} />
            </div>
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
                  {entry.seq === unreadBoundary && (
                    <li className="timeline-new-divider">
                      {t("chat.newMessages")}
                    </li>
                  )}
                  {entry.entry_kind === "context_divider" ? (
                    <li
                      key={entry.id}
                      className="discussion-context"
                      id={`message-${entry.id}`}
                      data-message-seq={entry.seq}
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
                      dmAgentName={
                        entry.author_principal_id === channel.dm_agent_id
                          ? channel.dm_agent_name
                          : undefined
                      }
                      parent={
                        entry.reply_to_message_id
                          ? messages.get(entry.reply_to_message_id)
                          : undefined
                      }
                      reply={
                        canSend &&
                        !isDm(channel.kind) &&
                        entry.thread_epoch === channel.thread_epoch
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
                      inView={history.inView(entry.seq)}
                      privateSource={channel.kind !== "public"}
                      selected={search.get("message") === entry.id}
                      onError={onError}
                    />
                  )}
                </Fragment>
              );
            })}
            <PendingMessages submission={submission} canSend={canSend} />
          </ol>
          {channel.agent_activities.length > 0 && (
            <ul
              className="discussion-messages"
              aria-label={t("chat.agentActivity")}
            >
              {channel.agent_activities.map((activity) => (
                <AgentActivity
                  key={activity.delivery_id}
                  activity={activity}
                  path={path}
                  project={effectiveProjectId}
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
        {(view.mode === "readingHistory" || selected) && (
          <Button
            variant="secondary"
            size="sm"
            className="timeline-jump"
            onClick={() => {
              view.setMode("seeking");
              history.jumpLatest();
              if (messageId) {
                const next = new URLSearchParams(search);
                next.delete("message");
                setSearch(next, { replace: true });
              }
            }}
          >
            {t(view.newMessages ? "chat.newMessages" : "chat.jumpLatest")} ↓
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
