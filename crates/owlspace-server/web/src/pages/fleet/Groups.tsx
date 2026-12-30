import { workspaceKey } from "../../api/query-keys.ts";
import { ValidationError } from "../../i18n/validation-error.ts";
import { useLocale } from "../../i18n/provider";
import { useQuery } from "@tanstack/react-query";
import { Link, useLocation, useSearchParams } from "react-router";
import { useState } from "react";
import { api, ensureOk, required, type Schema } from "../../api/session";
import { readable } from "../../api/workspace";
import { WorkspaceHeading } from "../Workspace";
import { workspaceAgentsOptions } from "../../api/fleet";
import type { Scope as ProjectScope } from "../../api/workspace-cache";
import { ConfirmAction } from "../../components/ui/Operations";
import {
  AgentBadge,
  Avatar,
  Button,
  EmptyState,
  Dialog,
  ErrorState,
  Field,
  Input,
  Skeleton,
  Combobox,
  Option,
} from "../../components/ui";
import { field, useAction } from "../../components/ui/action";
import { ActionMenu } from "../../components/ui/ActionMenu";
import { agentRuntimeIcon, MachineMark } from "./Runtime";

type Group = Schema<"WorkspaceGroup">;
type Machine = Schema<"MachineRegistration">;
type Agent = Schema<"AgentRegistration">;
type Person = {
  id: string;
  name: string;
  machine?: string;
  agent?: Agent;
  avatar?: string | null;
};

function GroupName({
  scope,
  group,
  close,
  refresh,
}: {
  scope: ProjectScope;
  group?: Group | undefined;
  close: () => void;
  refresh: () => Promise<unknown>;
}) {
  const { t } = useLocale();
  const action = useAction();
  const title = t(group ? "groups.renameGroup" : "groups.createGroup");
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
            if (!name) throw new ValidationError("validation.groupName");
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
            await refresh();
            close();
          });
        }}
      >
        <Field label={t("groups.groupName")}>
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
  fleet,
  editable,
  defaultAccess,
  agentsPath,
  refresh,
}: {
  scope: ProjectScope;
  group: Group;
  fleet: { machine: Machine; agents?: Agent[] | null }[];
  editable: boolean;
  defaultAccess: Schema<"DefaultAccess">;
  agentsPath: (_id: string) => string;
  refresh: () => Promise<unknown>;
}) {
  const { t } = useLocale();
  const where = useLocation();
  const [dialog, setDialog] = useState<"rename" | "delete" | null>(null);
  const [remove, setRemove] = useState<{
    kind: "machine" | "principal";
    id: string;
    name: string;
  } | null>(null);
  const action = useAction();
  const memberships = useQuery({
    queryKey: workspaceKey(scope, "fleet-group-memberships", "list"),
    meta: { clearOnAccessLoss: true },
    queryFn: async ({ signal }) =>
      required(
        await api.GET(
          "/api/browser/organizations/{org}/workspaces/{workspace}/memberships",
          { params: { path: scope }, signal },
        ),
      ),
  });
  const machines = fleet.map(({ machine }) => machine);
  const people: Person[] = (readable(memberships) ?? []).map((member) => ({
    id: member.principal_id,
    name: member.display_name,
    avatar: member.avatar_url,
  }));
  for (const { machine, agents } of fleet) {
    for (const agent of agents ?? [])
      people.push({
        id: agent.agent_id,
        name: agent.name,
        machine: machine.name,
        agent,
      });
  }
  const members = new Map(people.map((person) => [person.id, person]));
  const candidates = people.filter(
    ({ id }) => !group.principal_ids.includes(id),
  );
  function identity(person: Person) {
    const duplicate = people.some(
      (other) => other.id !== person.id && other.name === person.name,
    );
    const duplicateMachine =
      duplicate &&
      people.some(
        (other) =>
          other.id !== person.id &&
          other.name === person.name &&
          other.machine === person.machine,
      );
    return (
      <span className="group-identity">
        {person.agent ? (
          <AgentBadge
            name={person.name}
            status={person.agent.presence}
            {...agentRuntimeIcon(
              person.agent.observed_runtime_state?.effective.harness,
            )}
          />
        ) : (
          <Avatar name={person.name} src={person.avatar} />
        )}
        <span>
          <bdi>{person.name}</bdi>
          {duplicate && (
            <small className="meta">
              <bdi>
                {duplicateMachine || !person.machine
                  ? person.id.slice(0, 8)
                  : person.machine}
              </bdi>
            </small>
          )}
        </span>
      </span>
    );
  }
  const [copied, setCopied] = useState(false);
  const copyId = (id: string) =>
    void action.run(async () => {
      await navigator.clipboard.writeText(id);
      setCopied(true);
    });
  const ungranted = machines.filter(
    (machine) =>
      !group.machine_grants.some(
        (grant) => grant.machine_id === machine.machine_id,
      ),
  );
  const path = { ...scope, group: group.group_id };
  const grantMachine = (machine: string) =>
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
  return (
    <div className="stack group-controls">
      <header className="row spread operation-wrap group-detail-title">
        <h2>
          {group.name === "default" ? (
            t("groups.defaultGroup")
          ) : (
            <bdi>{group.name}</bdi>
          )}
        </h2>
        <div className="row">
          {copied && <small role="status">{t("common.copied")}</small>}
          <ActionMenu label={t("common.moreActions")}>
            <Button variant="quiet" onClick={() => copyId(group.group_id)}>
              {t("groups.copyId")}
            </Button>
            {group.name !== "default" && editable && (
              <>
                <Button variant="quiet" onClick={() => setDialog("rename")}>
                  {t("groups.renameGroup")}
                </Button>
                <Button
                  variant="quiet-danger"
                  onClick={() => setDialog("delete")}
                >
                  {t("groups.deleteGroup")}
                </Button>
              </>
            )}
          </ActionMenu>
        </div>
      </header>
      {group.name === "default" && (
        <p className="group-default-notice meta">
          {t(
            defaultAccess === "write"
              ? "groups.automatic"
              : "groups.inactiveAutomatic",
          )}
        </p>
      )}
      <div className="group-panels">
        <section className="group-panel stack">
          <h3>{t("groups.whoCanDispatch")}</h3>
          <ErrorState error={memberships.error} />
          {group.principal_ids.length === 0 && (
            <p className="muted">
              {t(
                group.name === "default"
                  ? "groups.noExplicitMembersWorkspaceDefaultAccessApplies"
                  : "groups.noExplicitMembers",
              )}
            </p>
          )}
          {group.principal_ids.map((id) => {
            const person = members.get(id) ?? {
              id,
              name: t("groups.unavailableMember"),
            };
            return (
              <div className="group-entry" key={id}>
                {identity(person)}
                <ActionMenu
                  label={t("groups.actionsFor", { name: person.name })}
                >
                  <Button variant="quiet" onClick={() => copyId(id)}>
                    {t("groups.copyId")}
                  </Button>
                  {editable && (
                    <Button
                      variant="quiet-danger"
                      onClick={() =>
                        setRemove({ kind: "principal", id, name: person.name })
                      }
                    >
                      {t("groups.removeMember")}
                    </Button>
                  )}
                </ActionMenu>
              </div>
            );
          })}
          {editable && candidates.length > 0 && (
            <form
              className="group-control-form"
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
              <Field label={t("groups.memberToAdd")}>
                <Combobox name="principal" defaultValue="" required>
                  <Option value="" disabled>
                    {t("members.chooseAMember")}
                  </Option>
                  {candidates.map((person) => (
                    <Option
                      key={person.id}
                      value={person.id}
                      presentation={identity(person)}
                    >
                      {person.name}
                    </Option>
                  ))}
                </Combobox>
              </Field>
              <Button type="submit" disabled={action.pending}>
                {t("groups.addMember")}
              </Button>
            </form>
          )}
        </section>
        <section className="group-panel stack">
          <h3>{t("groups.grantedMachines")}</h3>
          {group.machine_grants.length === 0 && (
            <p className="muted">{t("groups.noMachinesGranted")}</p>
          )}
          {group.machine_grants.map((grant) => {
            const machine = machines.find(
              ({ machine_id }) => machine_id === grant.machine_id,
            );
            const name = machine?.name ?? t("groups.unavailableMachine");
            const inactive = grant.automatic && defaultAccess !== "write";
            return (
              <div className="group-entry" key={grant.machine_id}>
                <span className="group-identity">
                  <MachineMark />
                  <span>
                    {machine ? (
                      <Link
                        to={agentsPath(grant.machine_id)}
                        state={where.state}
                      >
                        <bdi>{name}</bdi>
                      </Link>
                    ) : (
                      name
                    )}
                    {grant.automatic && (
                      <small className="meta">
                        {t(
                          inactive
                            ? "groups.inactiveAutomatic"
                            : "groups.automatic",
                        )}
                      </small>
                    )}
                  </span>
                </span>
                <ActionMenu label={t("groups.actionsFor", { name })}>
                  <Button
                    variant="quiet"
                    onClick={() => copyId(grant.machine_id)}
                  >
                    {t("groups.copyId")}
                  </Button>
                  {editable && inactive && machine && (
                    <Button
                      variant="quiet"
                      onClick={() => grantMachine(grant.machine_id)}
                    >
                      {t("groups.explicitGrant")}
                    </Button>
                  )}
                  {editable && (
                    <Button
                      variant="quiet-danger"
                      onClick={() =>
                        setRemove({
                          kind: "machine",
                          id: grant.machine_id,
                          name,
                        })
                      }
                    >
                      {t("groups.removeGrant")}
                    </Button>
                  )}
                </ActionMenu>
              </div>
            );
          })}
          {editable && ungranted.length > 0 && (
            <form
              className="group-control-form"
              onSubmit={(event) => {
                event.preventDefault();
                const machine = field(
                  new FormData(event.currentTarget),
                  "machine",
                );
                if (machine) grantMachine(machine);
              }}
            >
              <Field label={t("groups.machineToGrant")}>
                <Combobox name="machine" defaultValue="" required>
                  <Option value="" disabled>
                    {t("groups.chooseAMachine")}
                  </Option>
                  {ungranted.map((machine) => (
                    <Option key={machine.machine_id} value={machine.machine_id}>
                      {machine.name}
                    </Option>
                  ))}
                </Combobox>
              </Field>
              <Button type="submit" disabled={action.pending}>
                {t("groups.grantDispatch")}
              </Button>
            </form>
          )}
        </section>
      </div>
      <ErrorState error={action.error} />
      {dialog === "rename" && (
        <GroupName
          scope={scope}
          group={group}
          close={() => setDialog(null)}
          refresh={refresh}
        />
      )}
      {dialog === "delete" && (
        <ConfirmAction
          title={t("groups.deleteGroup2")}
          label={t("groups.deleteGroup")}
          detail={t("fleet.deleteGroupWarning", { name: group.name })}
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
              ? t("groups.removeDispatchGrant")
              : t("groups.removeGroupMember")
          }
          label={t("common.remove")}
          detail={
            <>
              {t("fleet.removeFromGroup", {
                person: remove.name,
                group: group.name,
              })}{" "}
              {t("groups.overlapHint")}
            </>
          }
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
  editable,
  defaultAccess,
  agentsPath,
  refresh,
}: {
  scope: ProjectScope;
  editable: boolean;
  defaultAccess: Schema<"DefaultAccess">;
  agentsPath: (_id: string) => string;
  refresh: () => Promise<unknown>;
}) {
  const { t } = useLocale();
  const [params] = useSearchParams();
  const machine = params.get("machine");
  const projection = useQuery(workspaceAgentsOptions(scope));
  const fleet = readable(projection);
  const machines = fleet?.map(({ machine }) => machine);
  const groups = useQuery({
    queryKey: workspaceKey(scope, "workspace-groups", "list"),
    meta: { clearOnAccessLoss: true },
    queryFn: async ({ signal }) =>
      required(
        await api.GET(
          "/api/browser/organizations/{org}/workspaces/{workspace}/groups",
          { params: { path: scope }, signal },
        ),
      ),
  });
  const [create, setCreate] = useState(false);
  const [expanded, setExpanded] = useState<{
    group: string;
    machine: string | null;
  }>();
  const rows = (readable(groups) ?? []).toSorted(
    (a, b) =>
      Number(b.name === "default") - Number(a.name === "default") ||
      a.name.localeCompare(b.name),
  );
  const filterName = machines?.find(
    ({ machine_id }) => machine_id === machine,
  )?.name;
  const chosen =
    (expanded?.machine === machine &&
      rows.find(({ group_id }) => group_id === expanded.group)) ||
    rows.find(({ machine_grants }) =>
      machine_grants.some(({ machine_id }) => machine_id === machine),
    ) ||
    rows[0];
  return (
    <section className="operation-section dispatch-groups">
      <WorkspaceHeading
        title={t("settings.dispatchGroups")}
        detail={t("groups.subtitle")}
      >
        {editable && (
          <Button variant="primary" onClick={() => setCreate(true)}>
            {t("groups.createGroup")}
          </Button>
        )}
      </WorkspaceHeading>
      {filterName && (
        <p className="muted">{t("groups.forMachine", { name: filterName })}</p>
      )}
      <ErrorState
        error={projection.error}
        again={() => void projection.refetch()}
      />
      {projection.isPending ? (
        <Skeleton label={t("runtime.loadingMachines")} />
      ) : (
        groups.isPending && <Skeleton label={t("groups.loadingGroups")} />
      )}
      <ErrorState error={groups.error} again={() => void groups.refetch()} />
      {machines && groups.isSuccess && !rows.length && (
        <EmptyState variant="section" title={t("groups.noGroups")} />
      )}
      {fleet && chosen && (
        <div className="group-workspace">
          <ul className="group-list" aria-label={t("settings.dispatchGroups")}>
            {rows.map((group) => (
              <li key={group.group_id}>
                <Button
                  className="group-picker"
                  variant="quiet"
                  aria-pressed={chosen.group_id === group.group_id}
                  onClick={() =>
                    setExpanded({ group: group.group_id, machine })
                  }
                >
                  <strong>
                    {group.name === "default" ? (
                      t("groups.defaultGroup")
                    ) : (
                      <bdi>{group.name}</bdi>
                    )}
                  </strong>
                  <small className="meta">
                    {t(
                      group.principal_ids.length === 1
                        ? "groups.memberCountOne"
                        : "groups.memberCount",
                      { count: group.principal_ids.length },
                    )}
                    {" · "}
                    {t(
                      group.machine_grants.length === 1
                        ? "groups.grantCountOne"
                        : "groups.grantCount",
                      { count: group.machine_grants.length },
                    )}
                  </small>
                </Button>
              </li>
            ))}
          </ul>
          <GroupControls
            key={chosen.group_id}
            scope={scope}
            group={chosen}
            fleet={fleet}
            editable={editable}
            defaultAccess={defaultAccess}
            agentsPath={agentsPath}
            refresh={refresh}
          />
        </div>
      )}
      {create && (
        <GroupName
          scope={scope}
          close={() => setCreate(false)}
          refresh={refresh}
        />
      )}
    </section>
  );
}
