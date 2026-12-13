import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import type { People } from "../../api/boards";
import {
  channelApi,
  channelPolicyOptions,
  creationApi,
  refreshDiscussions,
  type DiscussionPath,
} from "../../api/discussions";
import {
  api,
  ensureOk,
  queryClient,
  required,
  type Schema,
} from "../../api/session";
import { readable, titleCase, type Scope } from "../../api/workspace";
import { GuardThreshold, readThreshold } from "../../components/LoopGuard";
import { ProjectPicker } from "../../components/ProjectPicker";
import {
  Button,
  Dialog,
  ErrorState,
  Field,
  Input,
  Select,
  Textarea,
} from "../../components/ui/Primitives";
import { field, useAction } from "../../components/ui/action";

const postingOptions = [
  "all_members",
  "writers_only",
  "managers_only",
] as const;
const creationOptions = ["members_and_admins", "admins_only"] as const;
export function ChannelCreationPolicy({
  scope,
  editable,
}: {
  scope: Scope;
  editable: boolean;
}) {
  const action = useAction();
  const options = channelPolicyOptions(scope);
  const query = useQuery(options);
  const policy = readable(query);
  return (
    <section className="section">
      <h2>Channel creation</h2>
      <p className="muted">
        Choose who can create public and private Channels in this Workspace.
      </p>
      <ErrorState error={query.error} />
      {policy && (
        <form
          className="stack settings-form"
          key={`${policy.public}:${policy.private}`}
          onSubmit={(event) => {
            event.preventDefault();
            const data = new FormData(event.currentTarget);
            const publicPolicy = creationOptions.find(
              (value) => value === field(data, "public"),
            );
            const privatePolicy = creationOptions.find(
              (value) => value === field(data, "private"),
            );
            if (publicPolicy && privatePolicy)
              void action.run(async () => {
                required(
                  await api.PATCH(creationApi, {
                    params: { path: scope },
                    body: { public: publicPolicy, private: privatePolicy },
                  }),
                );
                await queryClient.invalidateQueries({
                  queryKey: options.queryKey,
                });
              });
          }}
        >
          {(["public", "private"] as const).map((kind) => (
            <Field key={kind} label={`${titleCase(kind)} Channel creation`}>
              <Select
                name={kind}
                defaultValue={policy[kind]}
                disabled={!editable || action.pending}
              >
                <option value="members_and_admins">Members and admins</option>
                <option value="admins_only">Admins only</option>
              </Select>
            </Field>
          ))}
          <ErrorState error={action.error} />
          {editable && (
            <Button disabled={action.pending} type="submit">
              Save creation policy
            </Button>
          )}
        </form>
      )}
    </section>
  );
}

type Channel = Schema<"ChannelSnapshot">;
function Memberships({
  path,
  channel,
  people,
}: {
  path: DiscussionPath;
  channel: Channel;
  people: People;
}) {
  const action = useAction();
  const [kind, setKind] = useState<"human" | "agent">("human");
  const change = (
    kind: Schema<"ChannelMemberKind">,
    id: string,
    role: Schema<"ChannelRole"> | null,
  ) =>
    action.run(async () => {
      const route = `${channelApi}/members/{kind}/{id}` as const;
      const params = { path: { ...path, kind, id } };
      if (role === null)
        ensureOk((await api.DELETE(route, { params })).response);
      else
        ensureOk((await api.PUT(route, { params, body: { role } })).response);
      await refreshDiscussions(path);
    });
  return (
    <section className="stack">
      <h3>Members &amp; managers</h3>
      <p className="muted">
        {channel.kind === "private"
          ? "Invite each Agent explicitly before it can participate in this private Channel."
          : "Assign explicit managers and collaborators."}
      </p>
      <ul className="collab-list">
        {channel.members.map((entry) => {
          const id = entry.account_id ?? entry.agent_id;
          if (!id) return null;
          const kind = entry.account_id ? "human" : "agent";
          const label =
            kind === "human"
              ? (people.roster.find((member) => member.account_id === id)
                  ?.display_name ?? "Workspace member")
              : (people.agents.find((agent) => agent.agent_id === id)?.name ??
                "Agent");
          return (
            <li className="collab-item" key={id}>
              <div className="row spread collab-wrap">
                <strong>{label}</strong>
                <div className="row collab-wrap">
                  <Select
                    aria-label={`${label} role`}
                    disabled={action.pending}
                    value={entry.role}
                    onChange={({ target }) =>
                      void change(
                        kind,
                        id,
                        target.value === "manager" ? "manager" : "member",
                      )
                    }
                  >
                    <option value="member">Member</option>
                    <option value="manager">Manager</option>
                  </Select>
                  <Button
                    variant="quiet"
                    disabled={action.pending}
                    onClick={() => void change(kind, id, null)}
                    aria-label={`Remove ${label}`}
                  >
                    Remove
                  </Button>
                </div>
              </div>
            </li>
          );
        })}
      </ul>
      <form
        className="stack"
        onSubmit={(event) => {
          event.preventDefault();
          const data = new FormData(event.currentTarget);
          void change(
            kind,
            field(data, "identity"),
            field(data, "role") === "manager" ? "manager" : "member",
          );
        }}
      >
        <div className="collab-form-grid">
          <Field label="Invite type">
            <Select
              value={kind}
              onChange={({ target }) =>
                setKind(target.value === "agent" ? "agent" : "human")
              }
            >
              <option value="human">Human</option>
              <option value="agent">Agent</option>
            </Select>
          </Field>
          <Field label={kind === "human" ? "Workspace member" : "Agent"}>
            <Select key={kind} name="identity" required>
              <option value="">
                Select {kind === "human" ? "a member" : "an Agent"}
              </option>
              {(kind === "human"
                ? people.roster.map((p) => ({
                    id: p.account_id,
                    name: p.display_name,
                  }))
                : people.agents
                    .filter((a) => a.credential_active)
                    .map((a) => ({ id: a.agent_id, name: a.name }))
              )
                .filter(
                  ({ id }) =>
                    !channel.members.some(
                      (m) => (m.account_id ?? m.agent_id) === id,
                    ),
                )
                .map(({ id, name }) => (
                  <option value={id} key={id}>
                    {name}
                  </option>
                ))}
            </Select>
          </Field>
          <Field label="Role">
            <Select name="role">
              <option value="member">Member</option>
              <option value="manager">Manager</option>
            </Select>
          </Field>
        </div>
        <ErrorState error={action.error} />
        <Button type="submit" disabled={action.pending}>
          Invite {kind === "human" ? "member" : "Agent"}
        </Button>
      </form>
    </section>
  );
}

export function ChannelSettings({
  path,
  channel,
  people,
  canManageProjects,
  close,
  onError,
}: {
  path: DiscussionPath;
  channel: Channel;
  people: People;
  canManageProjects: boolean;
  close: () => void;
  onError: (_error: unknown) => void;
}) {
  const action = useAction();
  const [confirm, setConfirm] = useState(false);
  async function update(body: Schema<"UpdateChannel">) {
    try {
      required(await api.PATCH(channelApi, { params: { path }, body }));
    } catch (error) {
      onError(error);
      throw error;
    }
    await refreshDiscussions(path);
  }
  return (
    <Dialog
      open
      title="Channel settings"
      close={close}
      dismissible={!action.pending}
    >
      {confirm ? (
        <div className="stack">
          <h3>Make #{channel.name} private?</h3>
          <p>
            Only authorized members and admins will retain access. This change
            is one-way.
          </p>
          <ErrorState error={action.error} />
          <div className="row">
            <Button onClick={() => setConfirm(false)} disabled={action.pending}>
              Back
            </Button>
            <Button
              disabled={action.pending}
              variant="primary"
              onClick={() =>
                void action.run(async () => {
                  await update({
                    action: "make_private",
                    expected_revision: channel.revision,
                  });
                  setConfirm(false);
                })
              }
            >
              Make private
            </Button>
          </div>
        </div>
      ) : (
        <div className="stack collab-settings">
          <form
            key={channel.revision}
            className="stack"
            onSubmit={(event) => {
              event.preventDefault();
              const data = new FormData(event.currentTarget);
              const posting_policy = postingOptions.find(
                (value) => value === field(data, "posting_policy"),
              );
              void action.run(() =>
                update({
                  action: "update",
                  expected_revision: channel.revision,
                  name: field(data, "name"),
                  topic: field(data, "topic"),
                  instructions: field(data, "instructions"),
                  posting_policy: posting_policy ?? "writers_only",
                  project_id: channel.project_id ?? null,
                  loop_guard_warning_override: readThreshold(data, "warning"),
                  loop_guard_hard_stop_override: readThreshold(
                    data,
                    "hard_stop",
                  ),
                }),
              );
            }}
          >
            <Field label="Channel name">
              <Input
                name="name"
                defaultValue={channel.name ?? ""}
                required
                readOnly={channel.is_default}
              />
            </Field>
            <Field label="Topic">
              <Input name="topic" defaultValue={channel.topic} />
            </Field>
            <Field label="Agent instructions">
              <Textarea
                name="instructions"
                defaultValue={channel.instructions}
              />
            </Field>
            <Field label="Posting policy">
              <Select
                name="posting_policy"
                defaultValue={channel.posting_policy ?? "writers_only"}
              >
                <option value="all_members">All members</option>
                <option value="writers_only">Writers only</option>
                <option value="managers_only">Managers only</option>
              </Select>
            </Field>
            <h3>Loop Guard</h3>
            <GuardThreshold
              name="warning"
              label="Warning threshold"
              value={channel.loop_guard_warning_override}
              effective={channel.effective_loop_guard?.warning}
            />
            <GuardThreshold
              name="hard_stop"
              label="Hard stop threshold"
              value={channel.loop_guard_hard_stop_override}
              effective={channel.effective_loop_guard?.hard_stop}
            />
            <ErrorState error={action.error} />
            <Button type="submit" variant="primary" disabled={action.pending}>
              Save Channel settings
            </Button>
          </form>
          <ProjectPicker
            scope={path}
            label="Channel project"
            selection={channel.project_id ?? null}
            canSelect
            canManageProjects={canManageProjects}
            onSelect={(project_id) =>
              update({
                action: "set_project",
                expected_revision: channel.revision,
                project_id,
              })
            }
          />
          <Memberships path={path} channel={channel} people={people} />
          {channel.kind === "public" && !channel.is_default && (
            <Button onClick={() => setConfirm(true)}>Change visibility</Button>
          )}
        </div>
      )}
    </Dialog>
  );
}
