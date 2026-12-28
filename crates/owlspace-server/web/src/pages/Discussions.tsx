import { CanvasPage } from "../components/layout/PageLayout";
import { WorkBar } from "../shell/WorkBar";
import { useLocale, type Translate } from "../i18n/provider";
import { SurfaceSkeleton } from "../components/ui/Loading";
import {
  AgentBadge,
  Avatar,
  Button,
  Dialog,
  EmptyState,
  ErrorState,
  Field,
  Icon,
  Input,
  Pill,
  SegmentedControl,
} from "../components/ui";
import { useQuery } from "@tanstack/react-query";
import {
  useEffect,
  useId,
  useRef,
  useState,
  useSyncExternalStore,
  type ReactNode,
} from "react";
import {
  Link,
  Navigate,
  useLocation,
  useNavigate,
  useSearchParams,
} from "react-router";
import { usePeople, type People } from "../api/boards";
import { discussionIdentity } from "../api/discussion-identity";
import {
  channelOptions,
  channelPolicyOptions,
  channelsApi,
  channelsOptions,
  isDm,
  refreshDiscussions,
} from "../api/discussions";
import { api, required, useScopeGeneration, type Schema } from "../api/session";
import { channelHistoryOptions } from "../api/discussion-queries";
import { accessLost, readable, type Scope } from "../api/workspace";
import { field, useAction } from "../components/ui/action";
import { AgentLabel } from "../components/AgentLabel";
import { codeLabel } from "../i18n/labels";
import { workspacePath } from "../routes";
import { runtimeReader } from "../shell/settings";
import { agentRuntimeIcon } from "./fleet/Runtime";
import {
  canManageWorkspace,
  isReadOnly,
  type WorkspaceProps,
} from "./Workspace";
import { ChannelDirectory } from "./discussions/ChannelDirectory";
import { TagField } from "./discussions/ChannelTags";
import { tagGroups, type TagChoice } from "../api/channel-tags";
import { ConversationDirectory } from "./discussions/ConversationDirectory";
import { ChannelGuide, DirectGuide } from "./discussions/DiscussionGuides";
import { ResponderField } from "./discussions/Settings";
import { Timeline } from "./discussions/Timeline";

type Channel = Schema<"Channel">;

const desktopDirectoryQuery = "(min-width: 1024px)";

function matchesDesktopDirectory() {
  return (
    typeof window !== "undefined" &&
    typeof window.matchMedia === "function" &&
    window.matchMedia(desktopDirectoryQuery).matches
  );
}

function subscribeDesktopDirectory(onChange: () => void) {
  if (typeof window === "undefined" || typeof window.matchMedia !== "function")
    return () => {};
  const media = window.matchMedia(desktopDirectoryQuery);
  media.addEventListener("change", onChange);
  return () => media.removeEventListener("change", onChange);
}

function useDesktopDirectory() {
  return useSyncExternalStore(
    subscribeDesktopDirectory,
    matchesDesktopDirectory,
    () => true,
  );
}

function channelTitle(
  channel: Channel,
  account: string,
  people: People,
  t: Translate,
) {
  if (channel.kind === "dm")
    return (
      people.agents.find((agent) => agent.agent_id === channel.dm_agent_id)
        ?.name ?? t("chat.agentDm")
    );
  if (channel.kind === "human_dm") {
    const peer =
      channel.human_low_account_id === account
        ? channel.human_high_account_id
        : channel.human_low_account_id;
    return (
      people.roster.find((person) => person.account_id === peer)
        ?.display_name ?? t("chat.humanDm")
    );
  }
  return `#${channel.name ?? t("chat.channel")}`;
}

function CreateChannel({
  people,
  scope,
  kinds,
  suggestions,
  select,
  close,
}: {
  scope: Scope;
  people: People;
  kinds: Schema<"ChannelVisibility">[];
  suggestions: TagChoice[];
  select: (_id: string) => void;
  close: () => void;
}) {
  const { t } = useLocale();
  const action = useAction();
  const [visibility, setVisibility] = useState<Schema<"ChannelVisibility">>(
    kinds[0] ?? "public",
  );
  const [responder, setResponder] = useState("");
  const [tags, setTags] = useState<string[]>([]);
  return (
    <Dialog
      open
      close={close}
      title={t("chat.createChannel")}
      dismissible={!action.pending}
    >
      <form
        className="stack"
        onSubmit={(event) => {
          event.preventDefault();
          const data = new FormData(event.currentTarget);
          const kind = kinds.find(
            (candidate) => candidate === field(data, "visibility"),
          );
          if (!kind) return;
          void action.run(async () => {
            const channel = required(
              await api.POST(channelsApi, {
                params: { path: scope },
                body: {
                  kind,
                  name: field(data, "name"),
                  topic: field(data, "topic"),
                  tags,
                  default_response_agent_id: responder || null,
                },
              }),
            );
            void refreshDiscussions(scope);
            close();
            select(channel.id);
          });
        }}
      >
        <Field label={t("chat.channelName")}>
          <Input name="name" autoFocus required />
        </Field>
        <Field label={t("chat.visibility")}>
          <SegmentedControl<Schema<"ChannelVisibility">>
            name="visibility"
            value={visibility}
            onChange={setVisibility}
            options={kinds.map((kind) => ({
              value: kind,
              label: t(
                kind === "public"
                  ? "chat.publicChannel"
                  : "chat.privateChannel",
              ),
            }))}
          />
        </Field>
        <Field label={t("chat.topic")}>
          <Input name="topic" />
        </Field>
        <TagField
          tags={tags}
          setTags={setTags}
          suggestions={suggestions}
          disabled={action.pending}
        />
        <ResponderField
          people={people}
          privateRoom={visibility === "private"}
          value={responder}
          change={setResponder}
          disabled={action.pending}
        />
        <ErrorState error={action.error} />
        <Button type="submit" variant="primary" disabled={action.pending}>
          {t("chat.createChannel")}
        </Button>
      </form>
    </Dialog>
  );
}

function Selected({
  scope,
  org,
  id,
  direct,
  account,
  people,
  grants,
  workspace,
  unread,
  cardLink,
  discussionLink,
  leadingTitle,
  directoryAction,
}: {
  scope: Scope;
  org: WorkspaceProps["org"];
  id: string;
  direct: boolean;
  account: string;
  people: People;
  grants: {
    workspaceWrite: boolean;
    workspaceAdmin: boolean;
    readOnly: boolean;
  };
  workspace: string;
  unread: boolean;
  cardLink: (_id: string) => string;
  discussionLink: (_dm: boolean) => string;
  leadingTitle?: ReactNode;
  directoryAction?: ReactNode;
}) {
  const { t } = useLocale();
  const { search, hash } = useLocation();
  const path = { ...scope, channel: id };
  const generation = useScopeGeneration(path);
  const detail = useQuery({
    ...channelOptions(path),
    refetchOnMount: "always",
  });
  // A previously opened URL needs fresh authorization before mounting history.
  // A transient refetch failure after authorization must not discard active drafts.
  const authorized = useRef(false);
  const fresh = detail.isFetchedAfterMount && detail.isSuccess;
  const lost = accessLost(detail.error);
  useQuery({
    ...channelHistoryOptions(path, generation),
    enabled: !lost,
    refetchOnMount: "always",
  });
  const [showLoading, setShowLoading] = useState(false);
  useEffect(() => {
    const timer = window.setTimeout(() => setShowLoading(true), 150);
    return () => window.clearTimeout(timer);
  }, []);
  const channel =
    fresh || (authorized.current && !lost) ? detail.data : undefined;
  useEffect(() => {
    if (lost || fresh) authorized.current = !lost;
  }, [fresh, lost]);
  if (channel && isDm(channel.kind) !== direct)
    return (
      <Navigate
        replace
        to={`${discussionLink(isDm(channel.kind))}${search}${hash}`}
      />
    );
  if (lost)
    return (
      <>
        <WorkBar
          title={
            leadingTitle ? (
              <span className="thread-title">
                {leadingTitle}
                <strong>{t("chat.unavailable")}</strong>
              </span>
            ) : undefined
          }
        >
          {directoryAction}
        </WorkBar>
        <EmptyState
          icon="chat"
          title={t("chat.unavailable")}
          detail={t("chat.unavailableDetail")}
        />
      </>
    );
  if (!channel)
    return (
      <>
        <WorkBar
          title={
            leadingTitle ? (
              <span className="thread-title">
                {leadingTitle}
                <strong>{t(direct ? "nav.dms" : "nav.channels")}</strong>
              </span>
            ) : undefined
          }
        >
          {directoryAction}
        </WorkBar>
        {detail.error ? (
          <ErrorState
            error={detail.error}
            again={() => void detail.refetch()}
          />
        ) : showLoading ? (
          <div className="discussion-history" aria-busy="true">
            <SurfaceSkeleton kind="timeline" />
          </div>
        ) : null}
      </>
    );
  return (
    <Timeline
      key={generation}
      path={path}
      org={org}
      channel={channel}
      title={channelTitle(channel, account, people, t)}
      people={people}
      account={account}
      workspace={workspace}
      unread={unread}
      cardLink={cardLink}
      leadingTitle={leadingTitle}
      directoryAction={directoryAction}
      onError={(error) => {
        if (accessLost(error)) void detail.refetch();
      }}
      {...grants}
    />
  );
}

export function Discussions({
  org,
  workspace,
  tenancy,
  direct,
  reference,
  account,
}: WorkspaceProps & {
  direct: boolean;
  reference: string | undefined;
  account: string;
}) {
  const { t } = useLocale();
  const directoryPaneId = useId();
  const toggleRef = useRef<HTMLButtonElement>(null);
  const scope = { org: org.organization_id, workspace: workspace.workspace_id };
  const readOnly = isReadOnly(org, workspace);
  const isViewer = workspace.effective_role === "viewer";
  const workspaceWrite = !readOnly && !isViewer;
  const workspaceAdmin = canManageWorkspace(org, workspace);
  const navigate = useNavigate();
  const where = useLocation();
  const [search, setSearch] = useSearchParams();
  const [desktopDirectoryOpen, setDesktopDirectoryOpen] = useState(true);
  const [mobileDirectoryOpen, setMobileDirectoryOpen] = useState(false);
  const isDesktopDirectory = useDesktopDirectory();
  const directoryOpen = isDesktopDirectory
    ? desktopDirectoryOpen
    : mobileDirectoryOpen;

  // Close transient drawer when switching accounts, organizations, workspaces, or pathnames.
  // Depend on pathname (not location.key) so stripping ?new=1 via replace keeps the drawer open.
  useEffect(() => {
    setMobileDirectoryOpen(false);
  }, [account, scope.org, scope.workspace, where.pathname]);

  // Close mobile directory drawer automatically when resizing to desktop width.
  useEffect(() => {
    if (!mobileDirectoryOpen || typeof window === "undefined") return;
    const media = window.matchMedia(desktopDirectoryQuery);
    const sync = () => {
      if (!media.matches) return;
      setMobileDirectoryOpen(false);
      requestAnimationFrame(() => toggleRef.current?.focus());
    };
    sync();
    media.addEventListener("change", sync);
    return () => media.removeEventListener("change", sync);
  }, [mobileDirectoryOpen]);

  const openNew = search.get("new") === "1";

  // Gracefully route legacy /dms?new=1 links straight into the Members & Agents directory.
  useEffect(() => {
    if (!direct || !openNew) return;
    if (isDesktopDirectory) setDesktopDirectoryOpen(true);
    else setMobileDirectoryOpen(true);
    setSearch(
      (previous) => {
        const next = new URLSearchParams(previous);
        next.delete("new");
        return next;
      },
      { replace: true },
    );
  }, [direct, openNew, isDesktopDirectory, setSearch]);

  const setOpenCreate = (value: boolean) =>
    setSearch(
      (previous) => {
        const next = new URLSearchParams(previous);
        if (value) next.set("new", "1");
        else next.delete("new");
        return next;
      },
      { replace: true },
    );

  const list = useQuery(channelsOptions(scope));
  const creation = useQuery({
    ...channelPolicyOptions(scope),
    enabled: !direct && workspaceWrite,
  });
  const policy = readable(creation);
  const people = usePeople(scope);
  const allChannels = readable(list) ?? [];
  const items = allChannels.filter(({ kind }) => isDm(kind) === direct);
  const kinds = (["public", "private"] as const).filter(
    (kind) =>
      workspaceWrite &&
      (workspaceAdmin || policy?.[kind] === "members_and_admins"),
  );
  const base = workspacePath(
    tenancy,
    org,
    workspace,
    direct ? "dms" : "channels",
  );
  const dmsBase = workspacePath(tenancy, org, workspace, "dms");
  const agentsBase = runtimeReader({ org, workspace })
    ? workspacePath(tenancy, org, workspace, "agents")
    : undefined;
  const selected = reference;
  const cardLink = (id: string) =>
    `${workspacePath(tenancy, org, workspace, "cards")}/${id}`;
  const select = (id: string) => navigate(`${base}/${id}`);
  const empty = !selected && list.isSuccess && !items.length;
  const canCreateChannel = !direct && kinds.length > 0;
  const createChannelAction = canCreateChannel && (
    <Button variant="primary" size="sm" onClick={() => setOpenCreate(true)}>
      {t("chat.createChannel")}
    </Button>
  );

  const toggleDirectory = () => {
    if (isDesktopDirectory) {
      setDesktopDirectoryOpen((current) => !current);
    } else {
      setMobileDirectoryOpen((current) => !current);
    }
  };

  const directoryAction = (
    <Button
      ref={toggleRef}
      size="sm"
      variant="quiet"
      className="discussion-directory-toggle"
      data-active={directoryOpen || undefined}
      aria-label={t(
        directoryOpen
          ? "discussions.hideDirectory"
          : "discussions.showDirectory",
      )}
      aria-controls={directoryPaneId}
      aria-expanded={directoryOpen}
      tooltip={t(
        directoryOpen
          ? "discussions.hideDirectory"
          : "discussions.showDirectory",
      )}
      icon={<Icon name="people" />}
      onClick={toggleDirectory}
    />
  );

  const mobileBack = selected ? (
    <Button
      size="sm"
      variant="quiet"
      className="discussion-mobile-back"
      aria-label={t(
        direct ? "discussions.backToDms" : "discussions.backToChannels",
      )}
      icon={<Icon name="back" />}
      onClick={() => navigate(base)}
    />
  ) : undefined;

  if (!direct && !selected)
    return (
      <CanvasPage className="discussion-surface channel-directory-page">
        <WorkBar>{!empty && createChannelAction}</WorkBar>
        {list.error ? (
          <ErrorState error={list.error} again={() => void list.refetch()} />
        ) : list.isPending ? (
          <SurfaceSkeleton kind="list" />
        ) : items.length ? (
          <ChannelDirectory channels={items} base={base} />
        ) : (
          <EmptyState
            illustration={<ChannelGuide />}
            title={t("discussions.noReadableChannels")}
          >
            {createChannelAction}
          </EmptyState>
        )}
        {openNew && canCreateChannel && (
          <CreateChannel
            people={people}
            scope={scope}
            kinds={kinds}
            suggestions={tagGroups(items).map(({ tag }) => tag)}
            select={select}
            close={() => setOpenCreate(false)}
          />
        )}
      </CanvasPage>
    );

  return (
    <CanvasPage
      className="discussion-surface discussion-page"
      data-selected-thread={selected ? "true" : undefined}
      data-directory-open={desktopDirectoryOpen ? "true" : undefined}
    >
      {!selected && (
        <WorkBar>
          {createChannelAction}
          {directoryAction}
        </WorkBar>
      )}
      <div className="discussion-workspace">
        <div className="discussion-main">
          {selected ? (
            <Selected
              key={`${account}:${scope.org}:${scope.workspace}:${selected}`}
              scope={scope}
              org={org}
              id={selected}
              discussionLink={(dm) =>
                `${workspacePath(tenancy, org, workspace, dm ? "dms" : "channels")}/${selected}`
              }
              direct={direct}
              people={people}
              account={account}
              workspace={workspace.name}
              unread={items.some(
                ({ id, has_unread }) => id === selected && has_unread,
              )}
              grants={{ workspaceWrite, workspaceAdmin, readOnly }}
              cardLink={cardLink}
              leadingTitle={mobileBack}
              directoryAction={directoryAction}
            />
          ) : (
            <div className="discussion-hub">
              {list.error ? (
                <ErrorState
                  error={list.error}
                  again={() => void list.refetch()}
                />
              ) : list.isPending ? (
                <SurfaceSkeleton kind="list" />
              ) : items.length > 0 ? (
                <nav
                  className="discussion-list"
                  aria-label={
                    direct
                      ? t("discussions.directMessages")
                      : t("discussions.channelList")
                  }
                >
                  <h2>
                    {direct
                      ? t("discussions.conversations")
                      : t("discussions.workspaceChannels")}
                  </h2>
                  <ul className="discussion-hub-items">
                    {items.map((channel) => {
                      const identity = discussionIdentity(
                        channel,
                        account,
                        people,
                        t,
                      );
                      const agentIcon =
                        channel.kind === "dm"
                          ? agentRuntimeIcon(identity.harness)
                          : undefined;
                      return (
                        <li key={channel.id}>
                          <Link
                            to={`${base}/${channel.id}`}
                            aria-current={
                              selected === channel.id ? "page" : undefined
                            }
                            className="discussion-link"
                          >
                            {direct ? (
                              <span className="directory-avatar">
                                {channel.kind === "dm" ? (
                                  <AgentBadge
                                    name={identity.name}
                                    status={identity.presence}
                                    {...agentIcon}
                                  />
                                ) : (
                                  <>
                                    <Avatar
                                      name={identity.name}
                                      src={identity.avatarUrl}
                                    />
                                    <i
                                      className={`presence-dot presence-dot--${identity.presence}`}
                                      role="img"
                                      aria-label={codeLabel(
                                        t,
                                        identity.presence,
                                      )}
                                    />
                                  </>
                                )}
                              </span>
                            ) : (
                              <span
                                className="discussion-channel-glyph"
                                aria-hidden="true"
                              >
                                {channel.kind === "private" ? (
                                  <Icon name="lock" />
                                ) : (
                                  "#"
                                )}
                              </span>
                            )}
                            <span className="discussion-link-label">
                              <span className="row">
                                <strong>
                                  <bdi>
                                    {channelTitle(channel, account, people, t)}
                                  </bdi>
                                </strong>
                                {channel.kind === "dm" && <AgentLabel />}
                              </span>
                              <span className="meta">
                                {channel.kind === "dm"
                                  ? t("chat.agentDm")
                                  : channel.kind === "human_dm"
                                    ? codeLabel(t, identity.presence)
                                    : channel.kind === "private"
                                      ? t("chat.privateChannel")
                                      : t("chat.publicChannel")}
                                {channel.archived_at &&
                                  t("common.archivedSuffix")}
                              </span>
                            </span>
                            {channel.has_unread_mention ? (
                              <span
                                aria-label={t("common.unreadMention")}
                                role="img"
                              >
                                <Pill>@</Pill>
                              </span>
                            ) : (
                              channel.has_unread && (
                                <span
                                  className="discussion-unread"
                                  aria-label={t("common.unread")}
                                  role="img"
                                />
                              )
                            )}
                          </Link>
                        </li>
                      );
                    })}
                  </ul>
                </nav>
              ) : empty ? (
                <EmptyState
                  illustration={direct ? <DirectGuide /> : <ChannelGuide />}
                  title={t(
                    direct
                      ? "discussions.noDirectMessagesYet"
                      : "discussions.noReadableChannels",
                  )}
                  {...(direct
                    ? !readOnly
                      ? { detail: t("discussions.chooseFromDirectory") }
                      : {}
                    : canCreateChannel
                      ? { detail: t("discussions.nameTopic") }
                      : {})}
                >
                  {createChannelAction}
                </EmptyState>
              ) : null}

              {direct && !list.isPending && !list.error && (
                <div className="discussion-mobile-directory">
                  <ConversationDirectory
                    scope={scope}
                    account={account}
                    dmsBase={dmsBase}
                    agentsBase={agentsBase}
                    selectedChannelId={selected}
                    channels={allChannels}
                    people={people}
                    readOnly={readOnly}
                    isViewer={isViewer}
                    embedded
                  />
                </div>
              )}
            </div>
          )}
        </div>

        <aside
          id={directoryPaneId}
          className="discussion-directory-pane"
          aria-label={t("discussions.directoryLabel")}
          hidden={!desktopDirectoryOpen}
        >
          <ConversationDirectory
            scope={scope}
            account={account}
            dmsBase={dmsBase}
            agentsBase={agentsBase}
            selectedChannelId={selected}
            channels={allChannels}
            people={people}
            readOnly={readOnly}
            isViewer={isViewer}
          />
        </aside>
      </div>

      <Dialog
        open={mobileDirectoryOpen}
        close={() => setMobileDirectoryOpen(false)}
        title={t("discussions.directoryLabel")}
        kind="conversation-directory"
        dismissOnBackdrop
      >
        <ConversationDirectory
          scope={scope}
          account={account}
          dmsBase={dmsBase}
          agentsBase={agentsBase}
          selectedChannelId={selected}
          channels={allChannels}
          people={people}
          readOnly={readOnly}
          isViewer={isViewer}
          embedded
          onNavigate={() => setMobileDirectoryOpen(false)}
        />
      </Dialog>

      {openNew && canCreateChannel && (
        <CreateChannel
          people={people}
          scope={scope}
          kinds={kinds}
          suggestions={tagGroups(allChannels).map(({ tag }) => tag)}
          select={select}
          close={() => setOpenCreate(false)}
        />
      )}
    </CanvasPage>
  );
}
