import { useQueries, useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { api, ensureOk, required, type Schema } from "../../api/session";
import type { ProjectScope } from "../../components/ProjectPicker";
import { ConfirmAction } from "../../components/ui/Operations";
import {
  Button,
  Dialog,
  ErrorState,
  Field,
  Input,
  Pill,
  Skeleton,
  Combobox,
  Option,
} from "../../components/ui";
import { field, useAction } from "../../components/ui/action";
import { machineBindingOptions } from "./Agents";

type Group = Schema<"WorkspaceGroup">;
type Machine = Schema<"MachineRegistration">;

function GroupName({
  scope,
  group,
  close,
  refresh,
}: {
  scope: ProjectScope;
  group?: Group | undefined;
  close: () => void;
  refresh: () => void;
}) {
  const action = useAction();
  const title = group ? "Rename Group" : "Create Group";
  return (
    <Dialog
      title={title}
      open
      close={() => {
        if (!action.pending) close();
      }}
    >
      <form
        className="stack"
        onSubmit={(event) => {
          event.preventDefault();
          const name = field(new FormData(event.currentTarget), "name").trim();
          void action.run(async () => {
            if (!name) throw new Error("Enter a Group name.");
            const body = { name };
            ensureOk(
              (group
                ? await api.PATCH(
                    "/api/browser/organizations/{org}/workspaces/{workspace}/groups/{group}",
                    {
                      params: { path: { ...scope, group: group.group_id } },
                      body,
                    },
                  )
                : await api.POST(
                    "/api/browser/organizations/{org}/workspaces/{workspace}/groups",
                    { params: { path: scope }, body },
                  )
              ).response,
            );
            refresh();
            close();
          });
        }}
      >
        <Field label="Group name">
          <Input
            name="name"
            defaultValue={group?.name ?? ""}
            maxLength={128}
            disabled={action.pending}
            required
          />
        </Field>
        <ErrorState error={action.error} />
        <Button variant="primary" type="submit" disabled={action.pending}>
          {title}
        </Button>
      </form>
    </Dialog>
  );
}

function GroupControls({
  scope,
  group,
  machines,
  editable,
  refresh,
}: {
  scope: ProjectScope;
  group: Group;
  machines: Machine[];
  editable: boolean;
  refresh: () => Promise<unknown>;
}) {
  const [dialog, setDialog] = useState<"rename" | "delete" | null>(null);
  const [remove, setRemove] = useState<{
    kind: "machine" | "principal";
    id: string;
    name: string;
  } | null>(null);
  const action = useAction();
  const memberships = useQuery({
    queryKey: ["fleet-group-memberships", scope],
    queryFn: async ({ signal }) =>
      required(
        await api.GET(
          "/api/browser/organizations/{org}/workspaces/{workspace}/memberships",
          { params: { path: scope }, signal },
        ),
      ),
  });
  // Agent principals use the Agent ID. Human principals come from Workspace memberships.
  const agentBindings = useQueries({
    queries: machines.map((machine) =>
      machineBindingOptions({ ...scope, machine: machine.machine_id }),
    ),
  });
  const members = new Map<string, string>(
    memberships.data?.map((member) => [
      member.principal_id,
      member.display_name,
    ]),
  );
  for (const binding of agentBindings)
    for (const agent of binding.data?.agents ?? [])
      members.set(agent.agent_id, `${agent.name} (Agent)`);
  const candidates = Array.from(members).filter(
    ([id]) => !group.principal_ids.includes(id),
  );
  const ungranted = machines.filter(
    (machine) =>
      !group.machine_grants.some(
        (grant) => grant.machine_id === machine.machine_id,
      ),
  );
  const path = { ...scope, group: group.group_id };
  return (
    <div className="stack group-controls">
      {group.name !== "default" && editable && (
        <div className="row operation-wrap">
          <Button onClick={() => setDialog("rename")}>Rename Group</Button>
          <Button variant="quiet" onClick={() => setDialog("delete")}>
            Delete Group
          </Button>
        </div>
      )}
      <div className="operation-card stack">
        <h3>Machine dispatch grants</h3>
        {group.machine_grants.length === 0 && (
          <p className="muted">No Machines granted.</p>
        )}
        {group.machine_grants.map((grant) => {
          const name =
            machines.find((machine) => machine.machine_id === grant.machine_id)
              ?.name ?? grant.machine_id;
          return (
            <div className="row spread operation-wrap" key={grant.machine_id}>
              <span>
                {name} {grant.automatic && <Pill>Automatic</Pill>}
              </span>
              {editable && (
                <Button
                  variant="quiet"
                  onClick={() =>
                    setRemove({ kind: "machine", id: grant.machine_id, name })
                  }
                >
                  Remove grant
                </Button>
              )}
            </div>
          );
        })}
        {editable && ungranted.length > 0 && (
          <form
            className="row operation-wrap group-control-form"
            onSubmit={(event) => {
              event.preventDefault();
              const machine = field(
                new FormData(event.currentTarget),
                "machine",
              );
              if (!machine) return;
              void action.run(async () => {
                ensureOk(
                  (
                    await api.PUT(
                      "/api/browser/organizations/{org}/workspaces/{workspace}/groups/{group}/machines/{machine}",
                      { params: { path: { ...path, machine } } },
                    )
                  ).response,
                );
                await refresh();
              });
            }}
          >
            <Field label="Machine to grant">
              <Combobox name="machine" defaultValue="" required>
                <Option value="" disabled>
                  Choose a Machine
                </Option>
                {ungranted.map((machine) => (
                  <Option key={machine.machine_id} value={machine.machine_id}>
                    {machine.name}
                  </Option>
                ))}
              </Combobox>
            </Field>
            <Button type="submit" disabled={action.pending}>
              Grant dispatch
            </Button>
          </form>
        )}
      </div>
      <div className="operation-card stack">
        <h3>Explicit Group members</h3>
        <ErrorState
          error={
            memberships.error ??
            agentBindings.find((binding) => binding.isError)?.error
          }
        />
        {group.principal_ids.length === 0 && (
          <p className="muted">
            No explicit members. Workspace default access applies separately.
          </p>
        )}
        {group.principal_ids.map((id) => (
          <div className="row spread operation-wrap" key={id}>
            <span>{members.get(id) ?? <code>{id}</code>}</span>
            {editable && (
              <Button
                variant="quiet"
                onClick={() =>
                  setRemove({
                    kind: "principal",
                    id,
                    name: members.get(id) ?? id,
                  })
                }
              >
                Remove member
              </Button>
            )}
          </div>
        ))}
        {editable && candidates.length > 0 && (
          <form
            className="row operation-wrap group-control-form"
            onSubmit={(event) => {
              event.preventDefault();
              const principal = field(
                new FormData(event.currentTarget),
                "principal",
              );
              if (!principal) return;
              void action.run(async () => {
                ensureOk(
                  (
                    await api.PUT(
                      "/api/browser/organizations/{org}/workspaces/{workspace}/groups/{group}/principals/{principal}",
                      { params: { path: { ...path, principal } } },
                    )
                  ).response,
                );
                await refresh();
              });
            }}
          >
            <Field label="Member to add">
              <Combobox name="principal" defaultValue="" required>
                <Option value="" disabled>
                  Choose a member
                </Option>
                {candidates.map(([id, name]) => (
                  <Option key={id} value={id}>
                    {name}
                  </Option>
                ))}
              </Combobox>
            </Field>
            <Button type="submit" disabled={action.pending}>
              Add member
            </Button>
          </form>
        )}
      </div>
      <ErrorState error={action.error} />
      {dialog === "rename" && (
        <GroupName
          scope={scope}
          group={group}
          close={() => setDialog(null)}
          refresh={() => void refresh()}
        />
      )}
      {dialog === "delete" && (
        <ConfirmAction
          title="Delete Group?"
          label="Delete Group"
          detail={`Deleting “${group.name}” removes all its members and dispatch grants.`}
          close={() => setDialog(null)}
          perform={async () => {
            ensureOk(
              (
                await api.DELETE(
                  "/api/browser/organizations/{org}/workspaces/{workspace}/groups/{group}",
                  { params: { path } },
                )
              ).response,
            );
            await refresh();
          }}
        />
      )}
      {remove && (
        <ConfirmAction
          title={
            remove.kind === "machine"
              ? "Remove dispatch grant?"
              : "Remove Group member?"
          }
          label="Remove"
          detail={`Remove “${remove.name}” from “${group.name}”. This can affect dispatches that depend on this Group.`}
          close={() => setRemove(null)}
          perform={async () => {
            ensureOk(
              (remove.kind === "machine"
                ? await api.DELETE(
                    "/api/browser/organizations/{org}/workspaces/{workspace}/groups/{group}/machines/{machine}",
                    { params: { path: { ...path, machine: remove.id } } },
                  )
                : await api.DELETE(
                    "/api/browser/organizations/{org}/workspaces/{workspace}/groups/{group}/principals/{principal}",
                    { params: { path: { ...path, principal: remove.id } } },
                  )
              ).response,
            );
            await refresh();
          }}
        />
      )}
    </div>
  );
}

export function DispatchGroups({
  scope,
  machines,
  editable,
}: {
  scope: ProjectScope;
  machines: Machine[];
  editable: boolean;
}) {
  const groups = useQuery({
    queryKey: ["workspace-groups", scope],
    queryFn: async ({ signal }) =>
      required(
        await api.GET(
          "/api/browser/organizations/{org}/workspaces/{workspace}/groups",
          { params: { path: scope }, signal },
        ),
      ),
  });
  const [create, setCreate] = useState(false);
  const [expanded, setExpanded] = useState<string | null>(null);
  return (
    <section className="operation-section">
      <header className="row spread operation-wrap operation-section-head">
        <div>
          <h2>Dispatch Groups</h2>
          <p className="muted">
            Groups control which Machines principals can dispatch to in this
            Workspace.
          </p>
        </div>
        {editable && (
          <Button onClick={() => setCreate(true)}>Create Group</Button>
        )}
      </header>
      {groups.isPending && <Skeleton label="Loading Groups" />}
      <ErrorState error={groups.error} again={() => void groups.refetch()} />
      {!!groups.data?.length && (
        <ul className="operation-list">
          {groups.data.map((group) => (
            <li key={group.group_id} className="operation-card stack">
              <div className="row spread operation-wrap">
                <div>
                  <strong>{group.name}</strong>
                  <p className="muted">
                    {group.machine_grants.length} Machine{" "}
                    {group.machine_grants.length === 1 ? "grant" : "grants"} ·{" "}
                    {group.principal_ids.length} explicit{" "}
                    {group.principal_ids.length === 1 ? "member" : "members"}
                  </p>
                </div>
                <Button
                  aria-expanded={expanded === group.group_id}
                  onClick={() =>
                    setExpanded((id) =>
                      id === group.group_id ? null : group.group_id,
                    )
                  }
                >
                  {expanded === group.group_id ? "Hide Group" : "View Group"}
                </Button>
              </div>
              {expanded === group.group_id && (
                <GroupControls
                  scope={scope}
                  group={group}
                  machines={machines}
                  editable={editable}
                  refresh={groups.refetch}
                />
              )}
            </li>
          ))}
        </ul>
      )}
      {create && (
        <GroupName
          scope={scope}
          close={() => setCreate(false)}
          refresh={() => void groups.refetch()}
        />
      )}
    </section>
  );
}
