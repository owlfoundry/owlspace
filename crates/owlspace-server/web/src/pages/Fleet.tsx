import { useQueries, useQuery } from "@tanstack/react-query";
import { useCallback, useRef, useState, type ReactNode } from "react";
import { Link, useLocation, useSearchParams } from "react-router";
import {
  canReadCloudBinding,
  cloudAgentCapabilities,
  workspaceCapabilities,
} from "../api/capabilities";
import {
  isFleetAuthorityQuery,
  organizationCloudQueries,
  queryAuthorityScope,
} from "../api/runtime-authority";
import { api, queryClient, required, type Schema } from "../api/session";
import { readable } from "../api/workspace";
import { workspaceMachineOptions } from "../components/ProjectPicker";
import {
  Button,
  Dialog,
  EmptyState,
  ErrorState,
  Icon,
  Pill,
  Skeleton,
} from "../components/ui";
import { codeLabel } from "../i18n/labels";
import { useLocale } from "../i18n/provider";
import {
  organizationSettingsPath,
  settingsPath,
  workspacePath,
} from "../routes";
import { CloudAgentSetup, cloudBindingOptions } from "./cloud/CloudAgents";
import { cloudConnectionsOptions } from "./cloud/Connections";
import { ProviderIcon, ProviderLabel } from "./cloud/providers";
import {
  AgentRow,
  machineBindingOptions,
  RegisterAgent,
  SchedulingInstructions,
} from "./fleet/Agents";
import { DispatchGroups } from "./fleet/Groups";
import { AgentIdentity, MachineMark } from "./fleet/Runtime";
import { WorkspaceHeading, type WorkspaceProps } from "./Workspace";

export type FleetProps = WorkspaceProps & { account: string };
export type OrganizationFleetProps = Pick<
  FleetProps,
  "org" | "tenancy" | "account"
>;
type Machine = Schema<"MachineRegistration">;
type Connection = Schema<"CloudConnection">;
type Agent = Schema<"AgentRegistration">;
type RuntimeConnection =
  | { id: string; name: string; source: "local"; machine: Machine }
  | { id: string; name: string; source: "cloud"; connection: Connection };

export function buildPath(
  { tenancy, org, workspace }: WorkspaceProps,
  page: "machines" | "agents" | "dispatch-groups",
  filter: Record<string, string> = {},
) {
  const path =
    page === "machines"
      ? organizationSettingsPath(tenancy, org, "machines")
      : settingsPath(tenancy, org, workspace, page);
  const params = new URLSearchParams(
    page === "machines"
      ? { workspace: workspace.workspace_id, ...filter }
      : filter,
  );
  return params.size ? `${path}?${params}` : path;
}

export function refreshRuntime(org: string, workspace?: string) {
  return queryClient.invalidateQueries({
    predicate: ({ queryKey }) => {
      const path = queryAuthorityScope(queryKey);
      return (
        path?.org === org &&
        (!workspace || !path.workspace || path.workspace === workspace) &&
        (isFleetAuthorityQuery(queryKey) ||
          (queryKey[0] === "workspace" && queryKey[3] === "fleet"))
      );
    },
  });
}

export function useOrganizationFleet(
  { org, account }: OrganizationFleetProps,
  includeLocal: boolean,
) {
  const admin = org.role === "owner" || org.role === "admin";
  const registrations = useQuery({
    queryKey: ["organization-machines", org.organization_id, admin, account],
    meta: { clearOnAccessLoss: true },
    enabled: includeLocal && org.role !== "viewer",
    queryFn: async ({ signal }) =>
      required(
        await api.GET("/api/browser/organizations/{org}/machines", {
          params: { path: { org: org.organization_id } },
          signal,
        }),
      ),
  });
  const [cloud] = useQueries({
    queries: organizationCloudQueries(admin, () =>
      cloudConnectionsOptions(org.organization_id),
    ),
  });
  return {
    registrations,
    cloud,
    refresh: () => refreshRuntime(org.organization_id),
  };
}

function useRuntime(props: FleetProps) {
  const { org, workspace } = props;
  const authority = workspaceCapabilities(org, workspace);
  const scope = { org: org.organization_id, workspace: workspace.workspace_id };
  const { cloud } = useOrganizationFleet(props, false);
  const attached = useQuery(workspaceMachineOptions(scope));
  const machines = readable(attached) ?? [];
  const clouds = cloud ? (readable(cloud) ?? []) : [];
  const connections: RuntimeConnection[] = machines.flatMap(
    (machine): RuntimeConnection[] => {
      if (machine.kind === "local_daemon")
        return [
          {
            id: machine.machine_id,
            name: machine.name,
            source: "local",
            machine,
          },
        ];
      const connection = clouds.find(
        ({ machine_id }) => machine_id === machine.machine_id,
      );
      return connection
        ? [
            {
              id: machine.machine_id,
              name: machine.name,
              source: "cloud",
              connection,
            },
          ]
        : [];
    },
  );
  return {
    authority,
    scope,
    cloud,
    attached,
    connections,
    refresh: () => refreshRuntime(scope.org, scope.workspace),
  };
}

type Runtime = ReturnType<typeof useRuntime>;

function CloudAgentRow({
  props,
  runtime,
  machine,
  agent,
  connection,
}: {
  props: FleetProps;
  runtime: Runtime;
  machine: Machine;
  agent: Agent;
  connection?: Connection;
}) {
  const { t } = useLocale();
  const [open, setOpen] = useState(false);
  const where = useLocation();
  const { authority, scope } = runtime;
  const mine = connection
    ? connection.owner_account_id === props.account
    : machine.owned_by_me;
  const capabilities = cloudAgentCapabilities(props.org, props.workspace, mine);
  const canReadBinding = canReadCloudBinding(!!connection, mine);
  const binding = useQuery({
    ...cloudBindingOptions(scope, machine.machine_id, agent.agent_id),
    enabled: canReadBinding,
    retry: false,
  });
  const bindingData = canReadBinding ? readable(binding) : undefined;
  const known = canReadBinding && (!!bindingData || !!connection);
  const unbound = bindingData && !bindingData.verified_at;
  const status = !agent.credential_active
    ? t("cloud.revoked")
    : unbound
      ? t("runtime.unbound")
      : codeLabel(t, agent.presence);
  return (
    <li className="runtime-row">
      <AgentIdentity
        agent={agent}
        secondary={
          <Link
            to={buildPath(props, "agents", { machine: machine.machine_id })}
            state={where.state}
          >
            <bdi>{machine.name}</bdi>
          </Link>
        }
      />
      <div className="runtime-state">
        <Pill
          tone={
            !agent.credential_active || unbound
              ? "warning"
              : agent.presence === "online"
                ? "success"
                : "neutral"
          }
        >
          {status}
        </Pill>
        {bindingData?.binding?.remote_agent_id && (
          <small className="muted">
            <bdi>{bindingData.binding.remote_agent_id}</bdi>
          </small>
        )}
      </div>
      {known && (
        <Button size="sm" onClick={() => setOpen(true)}>
          {t(
            capabilities.canCleanup
              ? "cloud.manageBinding"
              : "cloud.viewBinding",
          )}
        </Button>
      )}
      {open && known && (
        <CloudAgentSetup
          scope={scope}
          machine={machine.machine_id}

          agent={agent}
          canReadBinding={canReadBinding}
          catalogAccess={authority.organizationAdmin}
          mayWrite={
            authority.organizationAdmin &&
            capabilities.canWrite &&
            agent.owner_can_write
          }
          canCleanup={capabilities.canCleanup}
          canUnbind={capabilities.canUnbind}
          credentialChanged={(active) => {
            queryClient.setQueryData<Schema<"WorkspaceMachine">>(
              machineBindingOptions({ ...scope, machine: machine.machine_id })
                .queryKey,
              (current) =>
                current && {
                  ...current,
                  agents: current.agents.map((row) =>
                    row.agent_id === agent.agent_id
                      ? { ...row, credential_active: active }
                      : row,
                  ),
                },
            );
          }}
          close={() => setOpen(false)}
          refresh={() => void runtime.refresh()}
        />
      )}
    </li>
  );
}

function AddAgent({
  props,
  runtime,
  choices,
  initial,
  close,
}: {
  props: FleetProps;
  runtime: Runtime;
  choices: readonly RuntimeConnection[];
  initial?: string;
  close: () => void;
}) {
  const { t } = useLocale();
  const [id, setId] = useState(initial);
  const dialogControls = useRef<{ close: () => void; locked: boolean }>(null);
  const [locked, setLocked] = useState(false);
  const receiveDialogState = useCallback(
    (state: { close: () => void; locked: boolean }) => {
      dialogControls.current = state;
      setLocked(state.locked);
    },
    [],
  );
  const choice = choices.find((item) => item.id === id);
  const { scope, authority } = runtime;
  const where = useLocation();
  const next = <AgentNextSteps props={props} machine={choice?.id} />;
  const change = () => {
    dialogControls.current = null;
    setLocked(false);
    setId(undefined);
  };
  const shell = (
    body: ReactNode,
    state?: { close: () => void; locked: boolean },
  ) => (
    <>
      <div className="agent-source-summary row spread">
        {choice && (
          <span className="row">
            {choice.source === "local" ? (
              <MachineMark />
            ) : (
              <ProviderIcon kind={choice.connection.provider_kind} />
            )}
            <strong>{choice.name}</strong>
          </span>
        )}
        {!state?.locked && (
          <Button variant="quiet" size="sm" onClick={change}>
            {t("runtime.changeSource")}
          </Button>
        )}
      </div>
      {body}
    </>
  );
  return (
    <Dialog
      kind="agent-setup"
      open
      title={t("runtime.addAgent")}
      close={() => (dialogControls.current?.close ?? close)()}
      dismissible={!locked}
    >
      {choice ? (
        choice.source === "local" ? (
          <RegisterAgent
            key={id}
            path={{ ...scope, machine: choice.id }}
            machine={choice.name}
            observed={choice.machine.observed_runtime_capabilities}
            close={close}
            refresh={() => void runtime.refresh()}
            embed={shell}
            onDialogState={receiveDialogState}
            nextSteps={next}
          />
        ) : (
          <CloudAgentSetup
            key={id}
            scope={scope}
            machine={choice.id}
            mayWrite
            canReadBinding={false}
            catalogAccess={authority.organizationAdmin}
            canCleanup={false}
            canUnbind={false}
            credentialChanged={() => {}}
            close={close}
            refresh={() => void runtime.refresh()}
            embed={shell}
            onDialogState={receiveDialogState}
            nextSteps={next}
          />
        )
      ) : (
        <div className="stack agent-source-chooser">
          <h3>{t("runtime.chooseSource")}</h3>
          {(["cloud", "local"] as const).map((kind) => {
            const items = choices.filter((item) => item.source === kind);
            if (
              !items.length &&
              !(kind === "cloud"
                ? authority.organizationWrite
                : authority.machineEnroll)
            )
              return null;
            return (
              <section className="stack" key={kind}>
                <h4>
                  {t(
                    kind === "cloud"
                      ? "runtime.cloudSources"
                      : "runtime.localSources",
                  )}
                </h4>
                {items.map((item) => (
                  <button
                    key={item.id}
                    className="agent-source-option"
                    type="button"
                    onClick={() => setId(item.id)}
                  >
                    {item.source === "cloud" ? (
                      <ProviderIcon kind={item.connection.provider_kind} />
                    ) : (
                      <MachineMark />
                    )}
                    <span>
                      <strong>{item.name}</strong>
                      <small className="muted">
                        {item.source === "cloud" ? (
                          <ProviderLabel kind={item.connection.provider_kind} />
                        ) : (
                          t("provider.local")
                        )}
                      </small>
                    </span>
                    <Icon className="agent-source-arrow" name="chevron" />
                  </button>
                ))}
                {!items.length && (
                  <Link
                    to={buildPath(props, "machines", {
                      setup: kind,
                      return: "agents",
                    })}
                    state={where.state}
                  >
                    {t(
                      kind === "cloud"
                        ? "runtime.connectService"
                        : "runtime.attachMachine",
                    )}{" "}
                    →
                  </Link>
                )}
              </section>
            );
          })}
        </div>
      )}
    </Dialog>
  );
}

function AgentNextSteps({
  props,
  machine,
}: {
  props: FleetProps;
  machine: string | undefined;
}) {
  const { t } = useLocale();
  const where = useLocation();
  const { org, tenancy, workspace } = props;
  return (
    <div className="row operation-wrap runtime-next-steps">
      {workspace.effective_role === "admin" && (
        <Link
          state={where.state}
          to={buildPath(props, "dispatch-groups", machine ? { machine } : {})}
        >
          {t("runtime.inspectGroups")}
        </Link>
      )}
      <Link to={workspacePath(tenancy, org, workspace, "channels")}>
        {t("runtime.openGeneral")}
      </Link>
      <Link to={workspacePath(tenancy, org, workspace, "boards")}>
        {t("runtime.backToBoards")}
      </Link>
    </div>
  );
}

export function DispatchGroupsPage(props: FleetProps) {
  const { org, workspace } = props;
  const scope = { org: org.organization_id, workspace: workspace.workspace_id };
  return (
    <DispatchGroups
      scope={scope}
      editable={workspaceCapabilities(org, workspace).workspaceManage}
      defaultAccess={workspace.default_access}
      agentsPath={(machine) => buildPath(props, "agents", { machine })}
      refresh={() => refreshRuntime(scope.org, scope.workspace)}
    />
  );
}

export function AgentsPage(props: FleetProps) {
  const { t } = useLocale();
  const runtime = useRuntime(props);
  const { scope, authority, attached, cloud, connections, refresh } = runtime;
  const where = useLocation();
  const [params, setParams] = useSearchParams();
  const [adding, setAdding] = useState(false);
  const selected = params.get("machine") ?? "";
  const eligible = authority.organizationMember && authority.workspaceWrite;
  const canManageMachines = authority.organizationMember;
  const attachedMachines = readable(attached);
  const machines = attachedMachines ?? [];
  const sourcesReady =
    attachedMachines !== undefined && (!cloud || readable(cloud) !== undefined);
  const visible = machines.filter(
    (machine) => !selected || machine.machine_id === selected,
  );
  const registrations = useQueries({
    queries: visible.map((machine) =>
      machineBindingOptions({ ...scope, machine: machine.machine_id }),
    ),
  });
  const choices = connections.filter((item) =>
    item.source === "cloud"
      ? authority.organizationWrite &&
        item.connection.owner_account_id === props.account &&
        item.connection.api_key_configured
      : item.machine.owned_by_me && item.machine.credential_active,
  );
  const busy =
    attached.isPending ||
    cloud?.isPending ||
    registrations.some((result) => result.isPending);
  const error =
    attached.error ??
    cloud?.error ??
    registrations.find((result) => result.isError)?.error;
  const hasAgents = registrations.some(
    (result) => !!readable(result)?.agents.length,
  );
  const attach = buildPath(props, "machines", { return: "agents" });
  const select = (id?: string) =>
    setParams(id ? { machine: id } : {}, { state: where.state });
  const close = () => {
    setAdding(false);
    if (params.has("add"))
      setParams(
        (previous) => {
          const next = new URLSearchParams(previous);
          next.delete("add");
          return next;
        },
        { replace: true, state: where.state },
      );
  };
  const add = () => {
    if (sourcesReady) setAdding(true);
  };
  return (
    <div className="operations-page runtime-page">
      <WorkspaceHeading
        title={t("settings.agents")}
        detail={props.workspace.name}
      >
        {eligible && machines.length > 0 && (busy || hasAgents || selected) && (
          <Button variant="primary" onClick={add} disabled={!sourcesReady}>
            {t("runtime.addAgent")}
          </Button>
        )}
      </WorkspaceHeading>
      {machines.length > 0 && (
        <section
          className="attached-machines"
          aria-label={t("runtime.attachedMachines")}
        >
          <div className="row spread operation-wrap">
            <h2>{t("runtime.attachedMachines")}</h2>
            {canManageMachines && (
              <Link to={attach} state={where.state}>
                {t("runtime.attachMachineTitle")}
              </Link>
            )}
          </div>
          <div className="row operation-wrap">
            <Button
              variant={selected ? "quiet" : "secondary"}
              size="sm"
              aria-pressed={!selected}
              onClick={() => select()}
            >
              {t("runtime.allSources")}
            </Button>
            {machines.map((machine) => (
              <Button
                key={machine.machine_id}
                variant={
                  selected === machine.machine_id ? "secondary" : "quiet"
                }
                size="sm"
                aria-pressed={selected === machine.machine_id}
                icon={<MachineMark />}
                onClick={() => select(machine.machine_id)}
              >
                {machine.name}
              </Button>
            ))}
          </div>
          {selected && visible[0] && (
            <div className="stack machine-agent-summary">
              <div className="row spread operation-wrap">
                <strong>{visible[0].name}</strong>
                <div className="row operation-wrap">
                  {canManageMachines &&
                    (visible[0].owned_by_me || authority.organizationAdmin) && (
                      <Link
                        to={buildPath(props, "machines", {
                          machine: selected,
                          return: "agents",
                        })}
                        state={where.state}
                      >
                        {t("runtime.manageMachines")}
                      </Link>
                    )}
                  {authority.workspaceAdmin && (
                    <Link
                      to={buildPath(props, "dispatch-groups", {
                        machine: selected,
                      })}
                      state={where.state}
                    >
                      {t("runtime.inspectGroups")}
                    </Link>
                  )}
                </div>
              </div>
              {visible[0].kind === "local_daemon" && (
                <SchedulingInstructions
                  key={selected}
                  path={{ ...scope, machine: selected }}
                  edit={visible[0].owned_by_me && authority.workspaceWrite}
                />
              )}
            </div>
          )}
        </section>
      )}
      <ErrorState error={error} again={() => void refresh()} />
      {busy && <Skeleton label={t("fleet.loadingAgents")} />}
      {!busy &&
        !error &&
        !hasAgents &&
        (machines.length === 0 ? (
          <EmptyState
            variant="page"
            icon="monitor"
            title={t(
              authority.workspaceAdmin
                ? "runtime.noMachinesAttached"
                : "runtime.noMachinesAvailable",
            )}
            {...(authority.workspaceAdmin && canManageMachines
              ? { detail: t("runtime.attachBeforeRegistering") }
              : {})}
          >
            {canManageMachines && (
              <Link
                className="button button--primary"
                to={attach}
                state={where.state}
              >
                {t("runtime.attachMachineTitle")}
              </Link>
            )}
          </EmptyState>
        ) : selected ? (
          <EmptyState variant="filtered" title={t("runtime.noAgentsYet")}>
            <Button size="sm" onClick={() => select()}>
              {t("runtime.clearMachineFilter")}
            </Button>
          </EmptyState>
        ) : (
          <EmptyState
            variant="page"
            icon="sliders"
            title={t("runtime.noAgentsYet")}
            {...(eligible && !choices.length
              ? { detail: t("runtime.noEligibleSources") }
              : {})}
          >
            {eligible && (
              <Button variant="primary" onClick={add} disabled={!sourcesReady}>
                {t("runtime.addAgent")}
              </Button>
            )}
          </EmptyState>
        ))}
      {hasAgents && (
        <ul className="operation-list runtime-section">
          {visible.flatMap((machine, index) => {
            const result = registrations[index];
            const info = result && readable(result);
            const owns = machine.owned_by_me;
            const entry = connections.find(
              (item) => item.id === machine.machine_id,
            );
            return (info?.agents ?? []).map((agent) =>
              info?.provider_kind ? (
                <CloudAgentRow
                  key={agent.agent_id}
                  props={props}
                  runtime={runtime}
                  machine={machine}
                  agent={agent}
                  {...(entry?.source === "cloud"
                    ? { connection: entry.connection }
                    : {})}
                />
              ) : (
                <AgentRow
                  key={agent.agent_id}
                  agent={agent}
                  path={{
                    ...scope,
                    machine: machine.machine_id,
                    agent: agent.agent_id,
                  }}
                  observedMachine={machine.observed_runtime_capabilities}
                  source={
                    <Link
                      to={buildPath(props, "agents", {
                        machine: machine.machine_id,
                      })}
                      state={where.state}
                    >
                      <bdi>{machine.name}</bdi>
                    </Link>
                  }
                  reconnect={
                    machine.kind === "local_daemon" &&
                    owns &&
                    machine.credential_active &&
                    eligible
                  }
                  edit={
                    machine.kind === "local_daemon" &&
                    (owns || authority.organizationAdmin) &&
                    authority.workspaceWrite
                  }
                  cleanup={
                    machine.kind === "local_daemon" &&
                    (owns || authority.organizationAdmin) &&
                    (authority.workspaceMember || authority.organizationAdmin)
                  }
                  refresh={refresh}
                />
              ),
            );
          })}
        </ul>
      )}
      {eligible && (adding || (params.get("add") === "1" && sourcesReady)) && (
        <AddAgent
          props={props}
          runtime={runtime}
          choices={choices}
          initial={selected}
          close={close}
        />
      )}
    </div>
  );
}
