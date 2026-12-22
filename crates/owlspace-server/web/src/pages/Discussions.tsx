import { CanvasPage } from "../components/layout/PageLayout";
import { WorkBar } from "../shell/WorkBar";
import { useLocale, type Translate } from "../i18n/provider";
import { SurfaceSkeleton } from "../components/ui/Loading";
import { SegmentedControl } from "../components/ui";
import { useQuery } from "@tanstack/react-query";
import { useEffect, useRef, useState } from "react";
import {
  Link,
  Navigate,
  useLocation,
  useNavigate,
  useSearchParams,
} from "react-router";
import { usePeople, type People } from "../api/boards";
import {
  channelOptions,
  channelPolicyOptions,
  channelsApi,
  channelsOptions,
  isDm,
  openDm,
  refreshDiscussions,
} from "../api/discussions";
import { api, required, type Schema } from "../api/session";
import { accessLost, readable, type Scope } from "../api/workspace";
import {
  Button,
  Dialog,
  EmptyState,
  ErrorState,
  Field,
  Input,
  Pill,
  Select,
  Option,
  Combobox,
} from "../components/ui";
import { field, useAction } from "../components/ui/action";
import { AgentLabel } from "../components/AgentLabel";
import { workspacePath } from "../routes";
import {
  canManageWorkspace,
  isReadOnly,
  type WorkspaceProps,
} from "./Workspace";
import { ChannelGuide, DirectGuide } from "./discussions/DiscussionGuides";
import { ResponderField } from "./discussions/Settings";
import { Timeline } from "./discussions/Timeline";

type Channel = Schema<"Channel">;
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

function OpenDirect({
  scope,
  people,
  account,
  canWrite,
  select,
  close,
}: {
  scope: Scope;
  people: People;
  account: string;
  canWrite: boolean;
  select: (_id: string) => void;
  close: () => void;
}) {
  const { t } = useLocale();
  const action = useAction();
  const [kind, setKind] = useState<"human" | "agent">("human");
  return (
    <Dialog
      open
      close={close}
      title={t("chat.openDm")}
      dismissible={!action.pending}
    >
      <form
        className="stack"
        onSubmit={(event) => {
          event.preventDefault();
          const id = field(new FormData(event.currentTarget), "target");
          if (id)
            void action.run(async () => {
              const channel = await openDm(scope, kind, id);
              void refreshDiscussions(scope);
              close();
              select(channel.id);
            });
        }}
      >
        {canWrite && (
          <Field label={t("chat.type")}>
            <Select
              value={kind}
              onValueChange={(nextValue) =>
                setKind(nextValue === "agent" ? "agent" : "human")
              }
            >
              <Option value="human">{t("chat.humanDm")}</Option>
              <Option value="agent">{t("chat.agentDm")}</Option>
            </Select>
          </Field>
        )}
        <Field
          label={
            kind === "human"
              ? t("discussions.workspaceMember")
              : t("discussions.agent")
          }
        >
          <Combobox key={kind} name="target" required>
            <Option value="">
              {t(
                kind === "human"
                  ? "members.chooseAMember"
                  : "targetOrder.selectAnAgent",
              )}
            </Option>
            {kind === "human"
              ? people.roster
                  .filter((person) => person.account_id !== account)
                  .map((person) => (
                    <Option key={person.account_id} value={person.account_id}>
                      {person.display_name}
                    </Option>
                  ))
              : people.agents
                  .filter(
                    (agent) =>
                      agent.credential_active &&
                      agent.delivery_purposes.includes("attention"),
                  )
                  .map((agent) => (
                    <Option key={agent.agent_id} value={agent.agent_id}>
                      {t("identity.agentName", { name: agent.name })}
                    </Option>
                  ))}
          </Combobox>
        </Field>
        <ErrorState error={action.error} />
        <Button type="submit" variant="primary" disabled={action.pending}>
          {t("chat.open")}
        </Button>
      </form>
    </Dialog>
  );
}

function CreateChannel({
  people,
  scope,
  kinds,
  select,
  close,
}: {
  scope: Scope;
  people: People;
  kinds: Schema<"ChannelVisibility">[];
  select: (_id: string) => void;
  close: () => void;
}) {
  const { t } = useLocale();
  const action = useAction();
  const [visibility, setVisibility] = useState<Schema<"ChannelVisibility">>(
    kinds[0] ?? "public",
  );
  const [responder, setResponder] = useState("");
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
}) {
  const { t } = useLocale();
  const { search, hash } = useLocation();
  const path = { ...scope, channel: id };
  const detail = useQuery({
    ...channelOptions(path),
    refetchOnMount: "always",
  });
  // A previously opened URL needs fresh authorization before mounting history.
  // A transient refetch failure after authorization must not discard active drafts.
  const authorized = useRef(false);
  const fresh = detail.isFetchedAfterMount && detail.isSuccess;
  const lost = accessLost(detail.error);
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
      <EmptyState
        icon="chat"
        title={t("chat.unavailable")}
        detail={t("chat.unavailableDetail")}
      />
    );
  if (!channel)
    return detail.error ? (
      <ErrorState error={detail.error} again={() => void detail.refetch()} />
    ) : (
      <SurfaceSkeleton kind="timeline" />
    );
  return (
    <Timeline
      path={path}
      org={org}
      channel={channel}
      title={channelTitle(channel, account, people, t)}
      people={people}
      account={account}
      workspace={workspace}
      unread={unread}
      cardLink={cardLink}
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
  const scope = { org: org.organization_id, workspace: workspace.workspace_id };
  const readOnly = isReadOnly(org, workspace);
  const workspaceWrite = !readOnly && workspace.effective_role !== "viewer";
  const workspaceAdmin = canManageWorkspace(org, workspace);
  const navigate = useNavigate();
  const [search, setSearch] = useSearchParams();
  const open = search.get("new") === "1";
  const setOpen = (value: boolean) =>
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
  const items = (readable(list) ?? []).filter(
    ({ kind }) => isDm(kind) === direct,
  );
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
  const selected = reference ?? items.find((channel) => channel.is_default)?.id;
  const cardLink = (id: string) =>
    `${workspacePath(tenancy, org, workspace, "cards")}/${id}`;
  const select = (id: string) => navigate(`${base}/${id}`);
  const empty = !selected && list.isSuccess && !items.length;
  const canStart = direct ? !readOnly : kinds.length > 0;
  const start = canStart && (
    <Button variant="primary" onClick={() => setOpen(true)}>
      {direct ? t("discussions.openDm") : t("chat.createChannel")}
    </Button>
  );
  return (
    <CanvasPage
      className="discussion-surface discussion-page"
      data-selected-thread={selected ? "true" : undefined}
    >
      {!selected && !empty && !list.isPending && <WorkBar>{start}</WorkBar>}
      <div className="discussion-layout">
        <nav
          className="discussion-list"
          hidden={!!selected || empty}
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
          <ErrorState error={list.error} />
          {list.isPending && <SurfaceSkeleton kind="list" />}
          {items.map((channel) => (
            <Link
              key={channel.id}
              to={`${base}/${channel.id}`}
              aria-current={selected === channel.id ? "page" : undefined}
              className="discussion-link"
            >
              <span className="discussion-link-label">
                <span className="row">
                  <strong>
                    <bdi>{channelTitle(channel, account, people, t)}</bdi>
                  </strong>
                  {channel.kind === "dm" && <AgentLabel />}
                </span>
                <span className="meta">
                  {channel.kind === "dm"
                    ? t("chat.agentDm")
                    : channel.kind === "human_dm"
                      ? t("chat.humanDm")
                      : channel.kind === "private"
                        ? t("chat.privateChannel")
                        : t("chat.publicChannel")}
                  {channel.archived_at && t("common.archivedSuffix")}
                </span>
              </span>
              {channel.has_unread && (
                <span
                  className="discussion-unread"
                  aria-label={t("common.unread")}
                  role="img"
                />
              )}
              {channel.has_unread_mention && (
                <span aria-label={t("common.unreadMention")} role="img">
                  <Pill>@</Pill>
                </span>
              )}
            </Link>
          ))}
        </nav>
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
          />
        ) : empty ? (
          <EmptyState
            illustration={direct ? <DirectGuide /> : <ChannelGuide />}
            title={t(
              direct
                ? "discussions.noDirectMessagesYet"
                : "discussions.noReadableChannels",
            )}
            {...(canStart && {
              detail: t(
                direct ? "discussions.chooseContact" : "discussions.nameTopic",
              ),
            })}
          >
            {start}
          </EmptyState>
        ) : list.isSuccess ? (
          <EmptyState
            icon="chat"
            title={
              direct
                ? t("discussions.chooseAConversation")
                : t("discussions.chooseAChannel")
            }
          />
        ) : null}
      </div>
      {open &&
        canStart &&
        (direct ? (
          <OpenDirect
            scope={scope}
            people={people}
            account={account}
            canWrite={workspaceWrite}
            select={select}
            close={() => setOpen(false)}
          />
        ) : (
          <CreateChannel
            people={people}
            scope={scope}
            kinds={kinds}
            select={select}
            close={() => setOpen(false)}
          />
        ))}
    </CanvasPage>
  );
}
