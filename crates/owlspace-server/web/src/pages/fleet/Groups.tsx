import { ValidationError } from "../../i18n/validation-error.ts";
import { useLocale } from "../../i18n/provider";
import { useQueries, useQuery } from "@tanstack/react-query";
import { Link, useLocation, useSearchParams } from "react-router";
import { useState } from "react";
import { api, ensureOk, required, type Schema } from "../../api/session";
import { readable } from "../../api/workspace";
import { WorkspaceHeading } from "../Workspace";
import { workspaceMachineOptions } from "../../api/projects";
import type { Scope as ProjectScope } from "../../api/workspace-cache";
import { ConfirmAction } from "../../components/ui/Operations";
import {
  Button,
  EmptyState,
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
  machines,
  editable,
  defaultAccess,
  agentsPath,
  refresh,
}: {
  scope: ProjectScope;
  group: Group;
  machines: Machine[];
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
    queryKey: ["fleet-group-memberships", scope],
    meta: { clearOnAccessLoss: true },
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
    readable(memberships)?.map((member) => [
      member.principal_id,
      member.display_name,
    ]),
  );
  for (const binding of agentBindings)
    for (const agent of readable(binding)?.agents ?? [])
      members.set(agent.agent_id, t("fleet.namedAgent", { name: agent.name }));
  const candidates = Array.from(members).filter(
    ([id]) => !group.principal_ids.includes(id),
  );
  const ungranted = machines.filter(
    (machine) =>
      !group.machine_grants.some(
        (grant) =>
          grant.machine_id === machine.machine_id &&
          !(grant.automatic && defaultAccess !== "write"),
      ),
  );
  const path = { ...scope, group: group.group_id };
  return (
    <div className="stack group-controls">
      {group.name !== "default" && editable && (
        <div className="row operation-wrap">
          <Button onClick={() => setDialog("rename")}>
            {t("groups.renameGroup")}
          </Button>
          <Button variant="quiet" onClick={() => setDialog("delete")}>
            {t("groups.deleteGroup")}
          </Button>
        </div>
      )}
      <div className="stack">
        <h3>{t("groups.whoCanDispatch")}</h3>
        <ErrorState
          error={
            memberships.error ??
            agentBindings.find((binding) => binding.isError)?.error
          }
        />
        {group.principal_ids.length === 0 && (
          <p className="muted">
            {t(
              group.name === "default"
                ? "groups.noExplicitMembersWorkspaceDefaultAccessApplies"
                : "groups.noExplicitMembers",
            )}
          </p>
        )}
        {group.principal_ids.map((id) => (
          <div className="group-member" key={id}>
            <span className="group-principal">
              {members.get(id)}{" "}
              <code dir="ltr" className="muted">
                {id}
              </code>
            </span>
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
                {t("groups.removeMember")}
              </Button>
            )}
          </div>
        ))}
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
                {candidates.map(([id, name]) => (
                  <Option key={id} value={id}>
                    {name}
                  </Option>
                ))}
              </Combobox>
            </Field>
            <Button type="submit" disabled={action.pending}>
              {t("groups.addMember")}
            </Button>
          </form>
        )}
      </div>
      <div className="stack">
        <h3>{t("groups.grantedMachines")}</h3>
        {group.machine_grants.length === 0 && (
          <p className="muted">{t("groups.noMachinesGranted")}</p>
        )}
        {group.machine_grants.map((grant) => {
          const name =
            machines.find((machine) => machine.machine_id === grant.machine_id)
              ?.name ?? grant.machine_id;
          return (
            <div className="row spread operation-wrap" key={grant.machine_id}>
              <span>
                {machines.some(
                  ({ machine_id }) => machine_id === grant.machine_id,
                ) ? (
                  <Link to={agentsPath(grant.machine_id)} state={where.state}>
                    {name}
                  </Link>
                ) : (
                  name
                )}
                {grant.automatic && (
                  <Pill
                    tone={defaultAccess === "write" ? "neutral" : "warning"}
                  >
                    {t(
                      defaultAccess === "write"
                        ? "groups.automatic"
                        : "groups.inactiveAutomatic",
                    )}
                  </Pill>
                )}
              </span>
              {editable && (
                <Button
                  variant="quiet"
                  onClick={() =>
                    setRemove({ kind: "machine", id: grant.machine_id, name })
                  }
                >
                  {t("groups.removeGrant")}
                </Button>
              )}
            </div>
          );
        })}
        {group.name !== "default" && group.machine_grants.length > 0 && (
          <p className="muted">{t("groups.overlapHint")}</p>
        )}
        {editable && ungranted.length > 0 && (
          <form
            className="group-control-form"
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
            <Field label={t("groups.machineToGrant")}>
              <Combobox name="machine" defaultValue="" required>
                <Option value="" disabled>
                  {t("groups.chooseAMachine")}
                </Option>
                {ungranted.map((machine) => (
                  <Option key={machine.machine_id} value={machine.machine_id}>
                    {machine.name}
                    {group.machine_grants.some(
                      (grant) =>
                        grant.machine_id === machine.machine_id &&
                        grant.automatic,
                    )
                      ? ` · ${t("groups.explicitGrant")}`
                      : ""}
                  </Option>
                ))}
              </Combobox>
            </Field>
            <Button type="submit" disabled={action.pending}>
              {t("groups.grantDispatch")}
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
          detail={t("fleet.removeFromGroup", {
            person: remove.name,
            group: group.name,
          })}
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
  const projection = useQuery(workspaceMachineOptions(scope));
  const machines = readable(projection);
  const groups = useQuery({
    queryKey: ["workspace-groups", scope],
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
  const [expanded, setExpanded] = useState<string | null>();
  const rows = (readable(groups) ?? []).toSorted(
    (a, b) =>
      Number(b.name === "default") - Number(a.name === "default") ||
      a.name.localeCompare(b.name),
  );
  const filterName = machines?.find(
    ({ machine_id }) => machine_id === machine,
  )?.name;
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
      {machines && rows.length > 0 && (
        <ul className="operation-list collection-list">
          {rows.map((group) => {
            const matches = group.machine_grants.some(
              ({ machine_id }) => machine_id === machine,
            );
            const open =
              expanded === undefined
                ? matches ||
                  (group.name === "default" &&
                    !rows.some((row) =>
                      row.machine_grants.some(
                        ({ machine_id }) => machine_id === machine,
                      ),
                    ))
                : expanded === group.group_id;
            return (
              <li key={group.group_id} className="stack">
                <div className="row spread operation-wrap">
                  <div>
                    <strong>
                      {group.name === "default"
                        ? t("groups.defaultGroup")
                        : group.name}
                    </strong>
                    <p className="muted">
                      {t(
                        group.machine_grants.length === 1
                          ? "groups.grantCountOne"
                          : "groups.grantCount",
                        { count: group.machine_grants.length },
                      )}{" "}
                      ·{" "}
                      {t(
                        group.principal_ids.length === 1
                          ? "groups.memberCountOne"
                          : "groups.memberCount",
                        { count: group.principal_ids.length },
                      )}
                    </p>
                  </div>
                  <Button
                    aria-expanded={open}
                    onClick={() => setExpanded(open ? null : group.group_id)}
                  >
                    {t(open ? "groups.hideGroup" : "groups.viewGroup")}
                  </Button>
                </div>
                {open && (
                  <GroupControls
                    scope={scope}
                    group={group}
                    machines={machines}
                    editable={editable}
                    defaultAccess={defaultAccess}
                    agentsPath={agentsPath}
                    refresh={refresh}
                  />
                )}
              </li>
            );
          })}
        </ul>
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
