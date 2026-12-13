import { useQuery } from "@tanstack/react-query";
import { useEffect, useState } from "react";
import { Link, useNavigate } from "react-router";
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
import { api, queryClient, required, type Schema } from "../api/session";
import {
  accessLost,
  readable,
  workspaceKey,
  type Scope,
} from "../api/workspace";
import {
  Button,
  Dialog,
  EmptyState,
  ErrorState,
  Field,
  Input,
  Pill,
  Select,
  Skeleton,
} from "../components/ui/Primitives";
import { field, useAction } from "../components/ui/action";
import { workspacePath } from "../routes";
import {
  canManageWorkspace,
  isReadOnly,
  WorkspaceHeading,
  type WorkspaceProps,
} from "./Workspace";
import { Timeline } from "./discussions/Timeline";

type Channel = Schema<"Channel">;
function channelTitle(channel: Channel, account: string, people: People) {
  if (channel.kind === "dm")
    return (
      people.agents.find((agent) => agent.agent_id === channel.dm_agent_id)
        ?.name ?? "Agent DM"
    );
  if (channel.kind === "human_dm") {
    const peer =
      channel.human_low_account_id === account
        ? channel.human_high_account_id
        : channel.human_low_account_id;
    return (
      people.roster.find((person) => person.account_id === peer)
        ?.display_name ?? "Human DM"
    );
  }
  return `#${channel.name ?? "channel"}`;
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
  const action = useAction();
  const [kind, setKind] = useState<"human" | "agent">("human");
  return (
    <Dialog
      open
      close={close}
      title="Open direct message"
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
              select(channel.id);
              close();
            });
        }}
      >
        {canWrite && (
          <Field label="Conversation type">
            <Select
              value={kind}
              onChange={({ target }) =>
                setKind(target.value === "agent" ? "agent" : "human")
              }
            >
              <option value="human">Human DM</option>
              <option value="agent">Agent DM</option>
            </Select>
          </Field>
        )}
        <Field label={kind === "human" ? "Workspace member" : "Agent"}>
          <Select key={kind} name="target" required>
            <option value="">
              Choose {kind === "human" ? "a member" : "an Agent"}
            </option>
            {kind === "human"
              ? people.roster
                  .filter((person) => person.account_id !== account)
                  .map((person) => (
                    <option key={person.account_id} value={person.account_id}>
                      {person.display_name}
                    </option>
                  ))
              : people.agents
                  .filter(
                    (agent) =>
                      agent.credential_active &&
                      agent.delivery_purposes.includes("attention"),
                  )
                  .map((agent) => (
                    <option key={agent.agent_id} value={agent.agent_id}>
                      {agent.name}
                    </option>
                  ))}
          </Select>
        </Field>
        <ErrorState error={action.error} />
        <Button type="submit" variant="primary" disabled={action.pending}>
          Open conversation
        </Button>
      </form>
    </Dialog>
  );
}

function CreateChannel({
  scope,
  kinds,
  select,
  close,
}: {
  scope: Scope;
  kinds: Schema<"ChannelVisibility">[];
  select: (_id: string) => void;
  close: () => void;
}) {
  const action = useAction();
  return (
    <Dialog
      open
      close={close}
      title="Create Channel"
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
                },
              }),
            );
            void refreshDiscussions(scope);
            select(channel.id);
            close();
          });
        }}
      >
        <Field label="Channel name">
          <Input name="name" autoFocus required />
        </Field>
        <Field label="Visibility">
          <Select name="visibility">
            {kinds.map((kind) => (
              <option key={kind} value={kind}>
                {kind === "public" ? "Public" : "Private"}
              </option>
            ))}
          </Select>
        </Field>
        <Field label="Topic">
          <Input name="topic" />
        </Field>
        <ErrorState error={action.error} />
        <Button type="submit" variant="primary" disabled={action.pending}>
          Create Channel
        </Button>
      </form>
    </Dialog>
  );
}

function Selected({
  scope,
  id,
  direct,
  account,
  people,
  grants,
  workspace,
  unread,
  cardLink,
}: {
  scope: Scope;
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
}) {
  const path = { ...scope, channel: id };
  const detail = useQuery({
    ...channelOptions(path),
    refetchOnMount: "always",
  });
  // A previously opened URL needs fresh authorization before mounting history.
  const channel =
    detail.isFetchedAfterMount && detail.isSuccess ? detail.data : undefined;
  const lost = accessLost(detail.error);
  useEffect(() => {
    if (lost)
      queryClient.removeQueries({
        queryKey: workspaceKey(scope, "channels", id),
        predicate: (query) => query.queryKey.length > 5,
      });
  }, [lost, id, scope.org, scope.workspace]);
  if (lost || (channel && isDm(channel.kind) !== direct))
    return (
      <EmptyState
        title="Discussion unavailable"
        detail="The current account cannot read this discussion."
      />
    );
  if (!channel)
    return detail.error ? (
      <ErrorState error={detail.error} again={() => void detail.refetch()} />
    ) : (
      <Skeleton label="Loading discussion" />
    );
  return (
    <Timeline
      path={path}
      channel={channel}
      title={channelTitle(channel, account, people)}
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
  const scope = { org: org.organization_id, workspace: workspace.workspace_id };
  const readOnly = isReadOnly(org, workspace);
  const workspaceWrite = !readOnly && workspace.effective_role !== "viewer";
  const workspaceAdmin = canManageWorkspace(org, workspace);
  const navigate = useNavigate();
  const [open, setOpen] = useState(false);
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
  return (
    <div className="collab-surface discussion-surface">
      <WorkspaceHeading
        title={direct ? "Direct messages" : "Channels"}
        detail={
          direct
            ? "Private conversations with people and Agents in this Workspace."
            : "Workspace discussions with people and Agents."
        }
      >
        {(direct ? !readOnly : kinds.length > 0) && (
          <Button variant="primary" onClick={() => setOpen(true)}>
            {direct ? "Open DM" : "Create Channel"}
          </Button>
        )}
      </WorkspaceHeading>
      <div
        className="discussion-layout"
        data-selected={selected ? "true" : "false"}
      >
        <nav
          className="discussion-list"
          aria-label={direct ? "Direct messages" : "Channel list"}
        >
          <h2>{direct ? "Conversations" : "Workspace channels"}</h2>
          <ErrorState error={list.error} />
          {list.isPending && <Skeleton label="Loading discussions" />}
          {!list.isPending && !items.length && (
            <p className="muted">
              {direct ? "No direct messages yet." : "No readable Channels."}
            </p>
          )}
          {items.map((channel) => (
            <Link
              key={channel.id}
              to={`${base}/${channel.id}`}
              aria-current={selected === channel.id ? "page" : undefined}
              className="discussion-link"
            >
              <span className="discussion-link-label">
                <strong>{channelTitle(channel, account, people)}</strong>
                <span className="meta">
                  {channel.kind === "dm"
                    ? "Agent"
                    : channel.kind === "human_dm"
                      ? "Human"
                      : channel.kind === "private"
                        ? "Private"
                        : "Public"}
                  {channel.archived_at && " · Archived"}
                </span>
              </span>
              {channel.has_unread && (
                <span
                  className="discussion-unread"
                  aria-label="Unread"
                  role="img"
                />
              )}
              {channel.has_unread_mention && (
                <span aria-label="Unread mention" role="img">
                  <Pill>@</Pill>
                </span>
              )}
            </Link>
          ))}
        </nav>
        {selected ? (
          <Selected
            key={selected}
            scope={scope}
            id={selected}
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
        ) : (
          <EmptyState
            title={direct ? "Choose a conversation" : "Choose a Channel"}
            detail={
              direct
                ? "Open a DM with a Workspace member or Agent."
                : "Choose a public or private discussion from the list."
            }
          />
        )}
      </div>
      {open &&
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
            scope={scope}
            kinds={kinds}
            select={select}
            close={() => setOpen(false)}
          />
        ))}
    </div>
  );
}
