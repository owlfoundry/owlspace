import { useQueries, useQuery } from "@tanstack/react-query";
import {
  useCallback,
  useEffect,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { Link, useLocation, useNavigate } from "react-router";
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
import { machineAgentsOptions } from "../api/boards";
import { useWorkspaceProjection } from "../shell/WorkspaceProjection";
import { useLocalNavigation } from "../shell/NavigationGuard";
import { useSettingsEntry } from "../shell/SettingsNav";
import { AgentMessage } from "./fleet/AgentMessage";
import { AgentBadge, LocalMachineSteps } from "./fleet/LocalMachineSteps";
import { agentDmUnavailable } from "./fleet/agent-dm";
import {
  Button,
  Dialog,
  EmptyState,
  ErrorState,
  Icon,
  Pill,
  Skeleton,
  SegmentedControl,
  Select,
  Option,
} from "../components/ui";
import { codeLabel } from "../i18n/labels";
import { useLocale } from "../i18n/provider";
import {
  agentsQuery,
  organizationSettingsPath,
  settingsPath,
  workspacePath,
} from "../routes";
import { CloudAgentSetup, cloudBindingOptions } from "./cloud/CloudAgents";
import { cloudConnectionsOptions } from "./cloud/Connections";
import { ProviderIcon, ProviderLabel } from "./cloud/providers";
import {
  LocalAgentDetails,
  RegisterAgent,
  SchedulingInstructions,
} from "./fleet/Agents";
import { DispatchGroups } from "./fleet/Groups";
import { AgentIdentity, MachineMark } from "./fleet/Runtime";
import { AgentRuntimeAccounts } from "./fleet/AgentRuntimeAccounts";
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
      : page === "agents"
        ? workspacePath(tenancy, org, workspace, "agents")
        : settingsPath(tenancy, org, workspace, page);
  const params = new URLSearchParams(
    page === "machines"
      ? { workspace: workspace.workspace_id, ...filter }
      : filter,
  );
  return page === "agents"
    ? path + agentsQuery(params.toString())
    : params.size
      ? `${path}?${params}`
      : path;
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
  const cloud = useCloudConnections(org.organization_id, admin);
  return {
    registrations,
    cloud,
    refresh: () => refreshRuntime(org.organization_id),
  };
}

function useCloudConnections(org: string, admin: boolean) {
  const [cloud] = useQueries({
    queries: organizationCloudQueries(admin, () =>
      cloudConnectionsOptions(org),
    ),
  });
  return cloud;
}

function useRuntime(props: FleetProps) {
  const { org, workspace } = props;
  const { people } = useWorkspaceProjection();
  const authority = workspaceCapabilities(org, workspace);
  const scope = { org: org.organization_id, workspace: workspace.workspace_id };
  const cloud = useCloudConnections(scope.org, authority.organizationAdmin);
  const machines = people.fleet.map(({ machine }) => machine);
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
    people,
    connections,
    refresh: () => refreshRuntime(scope.org, scope.workspace),
  };
}

type Runtime = ReturnType<typeof useRuntime>;

function CloudAgentDetails({
  props,
  runtime,
  machine,
  agent,
  connection,
  close,
}: {
  props: FleetProps;
  runtime: Runtime;
  machine: Machine;
  agent: Agent;
  connection: Connection | undefined;
  close: () => void;
}) {
  const { authority, scope } = runtime;
  const mine = machine.owned_by_me;
  const capabilities = cloudAgentCapabilities(props.org, props.workspace, mine);
  const canReadBinding = canReadCloudBinding(!!connection, mine);
  if (!canReadBinding && !capabilities.canCleanup) return null;
  return (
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
        queryClient.setQueryData(
          machineAgentsOptions(scope, machine.machine_id).queryKey,
          (rows) =>
            rows?.map((row) =>
              row.agent_id === agent.agent_id
                ? { ...row, credential_active: active }
                : row,
            ),
        );
      }}
      close={close}
      refresh={() => void runtime.refresh()}
      embed={(body) => body}
    />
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
  const entry = useSettingsEntry(props.account);
  const guard = useLocalNavigation();
  const next = (agentId: string) => (
    <AgentNextSteps
      props={props}
      runtime={runtime}
      machine={choice?.id}
      agentId={agentId}
    />
  );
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
          <Button variant="quiet" size="sm" onClick={() => guard?.run(change)}>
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
                    state={entry}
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
  runtime,
  machine,
  agentId,
}: {
  props: FleetProps;
  runtime: Runtime;
  machine: string | undefined;
  agentId: string;
}) {
  const { t } = useLocale();
  const entry = useSettingsEntry(props.account);
  const { org, tenancy, workspace } = props;
  const agent = runtime.people.agents.find(
    (row) => row.agent_id === agentId && row.machine_id === machine,
  );
  return (
    <div className="row operation-wrap runtime-next-steps">
      {agent?.credential_active && (
        <AgentMessage
          scope={runtime.scope}
          account={props.account}
          agent={agent}
          destination={workspacePath(tenancy, org, workspace, "dms")}
          readOnly={!runtime.authority.workspaceWrite}
          refresh={runtime.refresh}
          nextStep
        />
      )}
      {workspace.effective_role === "admin" && (
        <Link
          state={entry}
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

function AgentSourceIllustration() {
  return (
    <svg viewBox="0 0 144 92">
      <rect x="14" y="11" width="94" height="64" rx="8" />
      <path d="M15 27h92M24 19h1m5 0h1m5 0h1" />
      <rect
        className="guide-panel"
        x="24"
        y="36"
        width="72"
        height="28"
        rx="5"
      />
      <path d="M33 46h12v8H33zm6 8v3m-4 0h8m9-10h25m-25 6h14" />
      <AgentBadge />
    </svg>
  );
}

export function AgentsPage(props: FleetProps) {
  const { t } = useLocale();
  const runtime = useRuntime(props);
  const { scope, authority, people, cloud, connections, refresh } = runtime;
  const where = useLocation();
  const navigate = useNavigate();
  const entry = useSettingsEntry(props.account);
  const guard = useLocalNavigation();
  const params = new URLSearchParams(where.search);
  const [adding, setAdding] = useState(false);
  const [agentId, setAgentId] = useState<string>();
  const requested = params.get("machine");
  const selected = people.fleet.some(
    ({ machine }) => machine.machine_id === requested,
  )
    ? requested
    : null;
  const eligible = authority.organizationMember && authority.workspaceWrite;
  const canManageMachines = authority.organizationMember;
  const sourcesReady =
    !people.fleetPending &&
    !people.fleetError &&
    (!cloud || readable(cloud) !== undefined);
  const visible = people.fleet.filter(
    ({ machine }) => !selected || machine.machine_id === selected,
  );
  const roster = visible.flatMap(({ machine, agents }) =>
    agents.map((agent) => ({ machine, agent })),
  );
  const inspector = roster.find(({ agent }) => agent.agent_id === agentId);
  const busy =
    people.fleetPending ||
    (!people.fleet.length && cloud?.isPending) ||
    visible.some(({ pending }) => pending);
  const error =
    people.fleetError ??
    cloud?.error ??
    visible.find(({ error }) => !!error)?.error;
  useEffect(() => {
    if (agentId && !inspector) setAgentId(undefined);
    if (!eligible) setAdding(false);
  }, [agentId, inspector, eligible]);

  const choices = connections.filter((item) =>
    item.source === "cloud"
      ? authority.organizationWrite &&
        item.connection.owner_account_id === props.account &&
        item.connection.api_key_configured
      : item.machine.owned_by_me && item.machine.credential_active,
  );
  const attach = buildPath(props, "machines", { return: "agents" });
  const destination = workspacePath(
    props.tenancy,
    props.org,
    props.workspace,
    "dms",
  );
  function filters(search: string, replace = false) {
    void navigate(
      { pathname: where.pathname, search, hash: where.hash },
      { replace },
    );
  }
  const select = (machine?: string) =>
    filters(
      agentsQuery(machine ? new URLSearchParams({ machine }).toString() : ""),
    );
  const close = () => {
    setAdding(false);
    if (params.has("add"))
      filters(agentsQuery(where.search, { includeAdd: false }), true);
  };
  const add = () => {
    if (sourcesReady) setAdding(true);
  };
  const inspect = (id?: string) => guard?.run(() => setAgentId(id));
  const cloudOf = (machine: Machine) => {
    const item = connections.find(({ id }) => id === machine.machine_id);
    return item?.source === "cloud" ? item.connection : undefined;
  };
  function message(agent: Agent, machine: Machine) {
    const knownBinding =
      machine.kind !== "local_daemon" &&
      canReadCloudBinding(!!cloudOf(machine), machine.owned_by_me)
        ? queryClient.getQueryData<Schema<"CloudBinding">>(
            cloudBindingOptions(scope, machine.machine_id, agent.agent_id)
              .queryKey,
          )
        : undefined;
    return {
      readOnly: !authority.workspaceWrite,
      unverified: !!knownBinding && !knownBinding.verified_at,
    };
  }
  return (
    <div className="list-page operations-page runtime-page">
      <WorkspaceHeading title={t("settings.agents")}>
        {eligible &&
          people.fleet.length > 0 &&
          (busy || roster.length > 0 || selected) && (
            <Button variant="primary" onClick={add} disabled={!sourcesReady}>
              {t("runtime.addAgent")}
            </Button>
          )}
      </WorkspaceHeading>
      {people.fleet.length > 0 && (
        <section className="attached-machines">
          <div className="row spread attached-machines-heading">
            <h2>{t("runtime.attachedMachines")}</h2>
            {canManageMachines && (
              <Link to={attach} state={entry}>
                {t("runtime.attachMachineTitle")}
              </Link>
            )}
          </div>
          <SegmentedControl
            label={t("runtime.attachedMachines")}
            variant="chips"
            value={selected ?? ""}
            onChange={select}
            options={[
              { value: "", label: t("runtime.allSources") },
              ...people.fleet.map(({ machine }) => ({
                value: machine.machine_id,
                label: machine.name,
                icon: (
                  <Icon
                    name={machine.kind === "local_daemon" ? "monitor" : "cloud"}
                  />
                ),
              })),
            ]}
          />
        </section>
      )}
      <ErrorState error={error} again={() => void refresh()} />
      {busy && !error && !roster.length && (
        <div aria-busy="true">
          <Skeleton label={t("fleet.loadingAgents")} />
        </div>
      )}
      {!busy &&
        !error &&
        !roster.length &&
        (!people.fleet.length ? (
          <div className={eligible ? "empty-guide" : undefined}>
            <EmptyState
              icon={eligible ? "bot" : "monitor"}
              title={t(
                authority.workspaceAdmin
                  ? "runtime.noMachinesAttached"
                  : "runtime.noMachinesAvailable",
              )}
              {...(eligible ? { detail: t("runtime.localAgentIntro") } : {})}
            >
              {canManageMachines && (
                <Link
                  className={
                    eligible
                      ? "button button--primary"
                      : "button button--secondary"
                  }
                  to={attach}
                  state={entry}
                >
                  {t(
                    eligible ? "runtime.chooseMachine" : "runtime.viewMachines",
                  )}
                </Link>
              )}
            </EmptyState>
            {eligible && <LocalMachineSteps />}
          </div>
        ) : selected ? (
          <EmptyState variant="filtered" title={t("runtime.noAgentsYet")}>
            <Button size="sm" onClick={() => select()}>
              {t("runtime.clearMachineFilter")}
            </Button>
          </EmptyState>
        ) : (
          <EmptyState
            icon="bot"
            title={t("runtime.noAgentsYet")}
            illustration={
              eligible &&
              sourcesReady &&
              choices.length > 0 && <AgentSourceIllustration />
            }
            {...(eligible &&
              sourcesReady && {
                detail: t(
                  choices.length
                    ? "runtime.agentSourceHint"
                    : "runtime.noEligibleSources",
                ),
              })}
          >
            {eligible && (
              <Button variant="primary" onClick={add} disabled={!sourcesReady}>
                {t("runtime.addAgent")}
              </Button>
            )}
          </EmptyState>
        ))}
      {roster.length > 0 && (
        <ul className="operation-list collection-list agent-roster">
          {roster.map(({ machine, agent }) => {
            const capabilities = message(agent, machine);
            const credentialHintId = `agent-credential-${agent.agent_id}`;
            return (
              <li className="runtime-row" key={agent.agent_id}>
                <button
                  type="button"
                  className="agent-roster-identity"
                  onClick={() => inspect(agent.agent_id)}
                >
                  <AgentIdentity
                    agent={agent}
                    secondary={
                      <>
                        <bdi>{machine.name}</bdi>
                        <span>
                          {machine.kind === "local_daemon"
                            ? t("provider.local")
                            : t("runtime.cloudSources")}
                        </span>
                      </>
                    }
                  />
                </button>
                <div className="row operation-wrap agent-readiness">
                  <Pill>{codeLabel(t, agent.presence)}</Pill>
                  <span id={credentialHintId}>
                    <Pill
                      tone={agent.credential_active ? "neutral" : "warning"}
                    >
                      {t(
                        agent.credential_active
                          ? "runtime.credentialActive"
                          : "runtime.noActiveCredential",
                      )}
                    </Pill>
                  </span>
                  {!agentDmUnavailable(agent, capabilities) && (
                    <small className="muted">
                      {t("runtime.attentionReady")}
                    </small>
                  )}
                </div>
                <div className="row operation-wrap agent-row-actions">
                  <AgentMessage
                    key={where.key}
                    scope={scope}
                    account={props.account}
                    agent={agent}
                    destination={destination}
                    refresh={refresh}
                    credentialHintId={credentialHintId}
                    {...capabilities}
                  />
                  <Button
                    variant="quiet"
                    size="sm"
                    aria-label={t("runtime.detailsForAgent", {
                      name: agent.name,
                    })}
                    onClick={() => inspect(agent.agent_id)}
                  >
                    {t("common.details")}
                  </Button>
                </div>
              </li>
            );
          })}
        </ul>
      )}
      {inspector && (
        <Dialog
          kind="agent-inspector"
          open
          title={t("agents.agentDetails")}
          close={() => inspect()}
          dismissOnBackdrop
        >
          <div className="agent-inspector stack" key={inspector.agent.agent_id}>
            <div className="row spread operation-wrap">
              <AgentIdentity
                agent={inspector.agent}
                secondary={<bdi>{inspector.machine.name}</bdi>}
                nameControl={
                  <Select
                    aria-label={t("agents.selectAgent")}
                    value={inspector.agent.agent_id}
                    onValueChange={inspect}
                    disabled={guard?.locked}
                  >
                    {roster.map(({ agent, machine }) => (
                      <Option
                        value={agent.agent_id}
                        key={agent.agent_id}
                        description={<bdi>{machine.name}</bdi>}
                      >
                        {agent.name}
                      </Option>
                    ))}
                  </Select>
                }
              />
              <AgentMessage
                scope={scope}
                account={props.account}
                agent={inspector.agent}
                destination={destination}
                refresh={refresh}
                nextStep
                {...message(inspector.agent, inspector.machine)}
              />
            </div>
            <div className="row operation-wrap">
              {canManageMachines &&
                (inspector.machine.owned_by_me ||
                  authority.organizationAdmin) && (
                  <Link
                    to={buildPath(props, "machines", {
                      machine: inspector.machine.machine_id,
                      return: "agents",
                    })}
                    state={entry}
                  >
                    {t("runtime.manageMachines")}
                  </Link>
                )}
              {authority.workspaceAdmin && (
                <Link
                  to={buildPath(props, "dispatch-groups", {
                    machine: inspector.machine.machine_id,
                  })}
                  state={entry}
                >
                  {t("runtime.inspectGroups")}
                </Link>
              )}
            </div>
            <AgentInspectorDetails
              {...inspector}
              props={props}
              runtime={runtime}
              connection={cloudOf(inspector.machine)}
              close={() => inspect()}
            />
          </div>
        </Dialog>
      )}
      {eligible && (adding || (params.get("add") === "1" && sourcesReady)) && (
        <AddAgent
          props={props}
          runtime={runtime}
          choices={choices}
          initial={selected ?? ""}
          close={close}
        />
      )}
    </div>
  );
}

function AgentInspectorDetails({
  props,
  runtime,
  machine,
  agent,
  connection,
  close,
}: {
  props: FleetProps;
  runtime: Runtime;
  machine: Machine;
  agent: Agent;
  connection: Connection | undefined;
  close: () => void;
}) {
  const { authority, scope, refresh } = runtime;
  const path = { ...scope, machine: machine.machine_id };
  const editSettings =
    (machine.owned_by_me || authority.organizationAdmin) &&
    authority.workspaceWrite;
  return (
    <>
      {machine.kind === "local_daemon" && (
        <AgentRuntimeAccounts
          path={{ ...path, agent: agent.agent_id }}
          account={props.account}
          owner={machine.owned_by_me}
          offline={agent.presence === "offline"}
          edit={
            machine.owned_by_me &&
            authority.organizationMember &&
            authority.workspaceWrite
          }
          harness={
            agent.observed_runtime_state?.effective.harness ??
            agent.desired_runtime_config?.harness
          }
        />
      )}
      <SchedulingInstructions path={path} edit={editSettings} />
      {machine.kind === "local_daemon" ? (
        <LocalAgentDetails
          path={{ ...path, agent: agent.agent_id }}
          agent={agent}
          observedMachine={machine.observed_runtime_capabilities}
          reconnect={
            machine.owned_by_me &&
            machine.credential_active &&
            authority.organizationMember &&
            authority.workspaceWrite
          }
          edit={editSettings}
          cleanup={
            (machine.owned_by_me || authority.organizationAdmin) &&
            (authority.workspaceMember || authority.organizationAdmin)
          }
          refresh={refresh}
        />
      ) : (
        <CloudAgentDetails
          {...{ props, runtime, machine, agent, connection, close }}
        />
      )}
    </>
  );
}
