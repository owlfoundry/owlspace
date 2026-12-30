import { useOrganizationMachines } from "./fleet/local-enrollment";
import { useQueries } from "@tanstack/react-query";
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
import { queryClient, type Schema } from "../api/session";
import { readable } from "../api/workspace";
import { machineAgentsOptions, workspaceAgentsOptions } from "../api/boards";
import { useWorkspaceProjection } from "../shell/WorkspaceProjection";
import { useLocalNavigation } from "../shell/NavigationGuard";
import { useSettingsEntry } from "../shell/SettingsNav";
import { ListPage } from "../components/layout/PageLayout";
import { AgentMessage } from "./fleet/AgentMessage";
import {
  AgentBadge as AgentIllustrationMark,
  LocalMachineSteps,
} from "./fleet/LocalMachineSteps";
import {
  AgentBadge,
  Button,
  Dialog,
  EmptyState,
  ErrorState,
  Icon,
  Pill,
  Skeleton,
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
  InheritedMachineInstructionsSummary,
  LocalAgentDetails,
  RegisterAgent,
  SchedulingInstructions,
} from "./fleet/Agents";
import { DispatchGroups } from "./fleet/Groups";
import {
  AgentIdentity,
  MachineMark,
  agentRuntimeIcon,
  runtimeName,
} from "./fleet/Runtime";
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
          (queryKey[0] === "workspace" &&
            (queryKey[3] === "fleet" || queryKey[3] === "agent-folders")))
      );
    },
  });
}

export function useOrganizationFleet(
  props: OrganizationFleetProps,
  includeLocal: boolean,
) {
  const { org } = props;
  const admin = org.role === "owner" || org.role === "admin";
  const registrations = useOrganizationMachines(props, includeLocal);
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
          workspaceAgentsOptions(scope).queryKey,
          (entries) =>
            entries?.map((entry) =>
              entry.machine.machine_id === machine.machine_id
                ? {
                    ...entry,
                    agents: entry.agents.map((row) =>
                      row.agent_id === agent.agent_id
                        ? {
                            ...row,
                            credential_active: active,
                            ...(active
                              ? {}
                              : {
                                  dm_eligible: false,
                                  response_eligible: false,
                                }),
                          }
                        : row,
                    ),
                  }
                : entry,
            ),
        );
        queryClient.setQueryData(
          machineAgentsOptions(scope, machine.machine_id).queryKey,
          (rows) =>
            rows?.map((row) =>
              row.agent_id === agent.agent_id
                ? {
                    ...row,
                    credential_active: active,
                    ...(active
                      ? {}
                      : { dm_eligible: false, response_eligible: false }),
                  }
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
  const navigate = useNavigate();
  const [pickedId, setPickedId] = useState<string | undefined>(undefined);
  const [userCleared, setUserCleared] = useState(false);
  const dialogControls = useRef<{ close: () => void; locked: boolean }>(null);
  const [locked, setLocked] = useState(false);
  const receiveDialogState = useCallback(
    (state: { close: () => void; locked: boolean }) => {
      dialogControls.current = state;
      setLocked(state.locked);
    },
    [],
  );
  const effectiveId = userCleared ? pickedId : (pickedId ?? initial);
  const choice = effectiveId
    ? choices.find((item) => item.id === effectiveId)
    : undefined;
  const { scope, authority } = runtime;
  const entry = useSettingsEntry(props.account);
  const guard = useLocalNavigation();
  const next = (agentId: string, liveAgent?: Agent) => (
    <AgentNextSteps
      props={props}
      runtime={runtime}
      machine={choice?.id}
      agentId={agentId}
      liveAgent={liveAgent}
    />
  );
  const change = () => {
    dialogControls.current = null;
    setLocked(false);
    setPickedId(undefined);
    setUserCleared(true);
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
  const renderDialog = (
    body: ReactNode,
    footer?: ReactNode,
    alert?: ReactNode,
  ) => (
    <Dialog
      kind="agent-setup"
      open
      title={t("runtime.addAgent")}
      close={() => (dialogControls.current?.close ?? close)()}
      dismissible={!locked}
      footer={footer}
      alert={alert}
    >
      {body}
    </Dialog>
  );
  if (choice?.source === "local") {
    return (
      <RegisterAgent
        key={choice.id}
        path={{ ...scope, machine: choice.id }}
        autoConnect={{
          owned: choice.machine.owned_by_me && choice.machine.credential_active,
          agentManagementHref: (agent) => buildPath(props, "agents", { agent }),
          onConversation: (channel) => {
            close();
            void navigate(
              `${workspacePath(props.tenancy, props.org, props.workspace, "dms")}/${channel}`,
              { state: { focusComposer: true } },
            );
          },
        }}
        machine={choice.name}
        workspaceName={props.workspace.name}
        observed={choice.machine.observed_runtime_capabilities}
        close={close}
        refresh={() => void runtime.refresh()}
        render={(content, footer, alert, state) =>
          renderDialog(shell(content, state), footer, alert)
        }
        onDialogState={receiveDialogState}
        nextSteps={next}
      />
    );
  }
  return renderDialog(
    choice ? (
      <CloudAgentSetup
        key={choice.id}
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
                  onClick={() => {
                    setPickedId(item.id);
                    setUserCleared(false);
                  }}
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
    ),
  );
}

function AgentNextSteps({
  props,
  runtime,
  machine,
  agentId,
  liveAgent,
}: {
  props: FleetProps;
  runtime: Runtime;
  machine: string | undefined;
  agentId: string;
  liveAgent?: Agent | undefined;
}) {
  const { t } = useLocale();
  const entry = useSettingsEntry(props.account);
  const { org, tenancy, workspace } = props;
  const agent =
    liveAgent ??
    runtime.people.agents.find(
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
          isViewer={workspace.effective_role === "viewer"}
          refresh={runtime.refresh}
          buttonVariant="primary"
          offlineQueueLabel
          nextStep
          hideWhenUnavailable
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
      <AgentIllustrationMark />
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
  const [inspectorTab, setInspectorTab] = useState<InspectorTab>("overview");
  const requested = params.get("machine")?.trim() || undefined;
  const selected =
    requested &&
    people.fleet.some(({ machine }) => machine.machine_id === requested)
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
  const requestedAgent = params.get("agent");
  const inspector = roster.find(
    ({ agent }) => agent.agent_id === (requestedAgent ?? agentId),
  );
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
  const requestedRefreshRef = useRef<string | undefined>(undefined);
  const refreshRequested = useRef(refresh);
  refreshRequested.current = refresh;
  const hasRequestedChoice = Boolean(
    requested && choices.some((item) => item.id === requested),
  );
  useEffect(() => {
    if (!eligible || params.get("add") !== "1" || !requested) {
      requestedRefreshRef.current = undefined;
      return;
    }
    if (hasRequestedChoice) return;
    const key = `${scope.org}:${scope.workspace}:${requested}`;
    if (requestedRefreshRef.current === key) return;
    requestedRefreshRef.current = key;
    void refreshRequested.current();
  }, [
    eligible,
    requested,
    hasRequestedChoice,
    scope.org,
    scope.workspace,
    where.search,
  ]);
  const empty = !busy && !error && !roster.length;
  const needsMachine =
    empty && !selected && eligible && sourcesReady && !choices.length;
  const attach = buildPath(props, "machines", { return: "agents" });
  const machineAction = canManageMachines && (
    <Link
      className={
        eligible ? "button button--primary" : "button button--secondary"
      }
      to={attach}
      state={entry}
    >
      {t(eligible ? "runtime.chooseMachine" : "runtime.viewMachines")}
    </Link>
  );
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
  const addAction = eligible && (
    <Button
      variant="primary"
      onClick={() => setAdding(true)}
      disabled={!sourcesReady}
    >
      {t("runtime.addAgent")}
    </Button>
  );
  const inspect = (id?: string, tab: InspectorTab = "overview") =>
    guard?.run(() => {
      setAgentId(id);
      setInspectorTab(tab);
      if (requestedAgent) {
        params.delete("agent");
        filters(agentsQuery(params.toString()), true);
      }
    });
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
  const agentStatus = (
    agent: Agent,
    capabilities: ReturnType<typeof message>,
  ) => {
    const needsSetup = !agent.credential_active || capabilities.unverified;
    const tone = needsSetup
      ? ("warning" as const)
      : agent.presence === "online"
        ? ("success" as const)
        : agent.presence === "busy"
          ? ("accent" as const)
          : ("neutral" as const);
    const label = needsSetup
      ? t("runtime.statusNeedsSetup")
      : codeLabel(
          t,
          agent.presence === "online" || agent.presence === "busy"
            ? agent.presence
            : "offline",
        );
    return { needsSetup, tone, label };
  };
  return (
    <ListPage className="operations-page runtime-page agent-directory-page">
      <WorkspaceHeading title={t("settings.agents")}>
        {people.fleet.length > 0 &&
          (busy || roster.length > 0 || selected) &&
          addAction}
      </WorkspaceHeading>
      {people.fleet.length > 0 && (
        <div className="agent-directory-toolbar">
          <div className="row agent-directory-filters">
            <Select
              controlSize="md"
              aria-label={t("runtime.attachedMachines")}
              value={selected ?? ""}
              onValueChange={(next) => select(next || undefined)}
            >
              <Option value="">{t("runtime.allSources")}</Option>
              {people.fleet.map(({ machine }) => (
                <Option key={machine.machine_id} value={machine.machine_id}>
                  {machine.name}
                </Option>
              ))}
            </Select>
            {!busy && roster.length > 0 && (
              <span className="muted agent-directory-count">
                {t("fleet.countVisible", { count: roster.length })}
              </span>
            )}
          </div>
          {canManageMachines && !needsMachine && (
            <Link
              className="button button--secondary button--sm"
              to={attach}
              state={entry}
            >
              <Icon name="monitor" />
              {t("runtime.attachMachineTitle")}
            </Link>
          )}
        </div>
      )}
      <ErrorState error={error} again={() => void refresh()} />
      {busy && !error && !roster.length && (
        <div aria-busy="true">
          <Skeleton label={t("fleet.loadingAgents")} />
        </div>
      )}
      {empty &&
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
              {machineAction}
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
            {needsMachine ? machineAction : addAction}
          </EmptyState>
        ))}
      {roster.length > 0 && (
        <ul className="operation-list collection-list agent-roster">
          {roster.map(({ machine, agent }) => {
            const capabilities = message(agent, machine);
            const status = agentStatus(agent, capabilities);
            const harness = agent.observed_runtime_state?.effective.harness;
            return (
              <li className="agent-colleague-row" key={agent.agent_id}>
                <button
                  type="button"
                  className="agent-roster-identity"
                  onClick={() => inspect(agent.agent_id)}
                >
                  <AgentBadge
                    name={agent.name}
                    status={agent.presence}
                    {...agentRuntimeIcon(harness)}
                  />
                  <span className="agent-roster-copy">
                    <span className="row operation-wrap agent-roster-name">
                      <strong>
                        <bdi>{agent.name}</bdi>
                      </strong>
                      <Pill tone={status.tone}>{status.label}</Pill>
                    </span>
                    <span className="meta">
                      <bdi>
                        {harness
                          ? runtimeName(harness)
                          : t("runtime.noneSelected")}
                      </bdi>{" "}
                      · <bdi>{machine.name}</bdi>
                    </span>
                  </span>
                </button>
                <div className="agent-row-actions">
                  {status.needsSetup ? (
                    <Button
                      variant="secondary"
                      size="sm"
                      aria-label={t("runtime.detailsForAgent", {
                        name: agent.name,
                      })}
                      onClick={() => inspect(agent.agent_id, "runtime")}
                    >
                      {t("agents.configureBinding")}
                    </Button>
                  ) : (
                    <AgentMessage
                      key={where.key}
                      scope={scope}
                      account={props.account}
                      agent={agent}
                      destination={destination}
                      refresh={refresh}
                      offlineQueueLabel
                      buttonVariant="secondary"
                      isViewer={props.workspace.effective_role === "viewer"}
                      {...capabilities}
                    />
                  )}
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
          title={inspector.agent.name}
          close={() => inspect()}
          dismissOnBackdrop
        >
          <AgentInspectorDrawer
            key={`${inspector.agent.agent_id}${where.hash}`}
            inspector={inspector}
            initialTab={
              where.hash === "#agent-folders"
                ? "runtime"
                : requestedAgent
                  ? "overview"
                  : inspectorTab
            }
            roster={roster}
            props={props}
            runtime={runtime}
            destination={destination}
            entry={entry}
            canManageMachines={canManageMachines}
            status={agentStatus(
              inspector.agent,
              message(inspector.agent, inspector.machine),
            )}
            capabilities={message(inspector.agent, inspector.machine)}
            connection={cloudOf(inspector.machine)}
            selectAgent={inspect}
            guardLocked={Boolean(guard?.locked)}
            close={() => inspect()}
          />
        </Dialog>
      )}
      {eligible && (adding || (params.get("add") === "1" && sourcesReady)) && (
        <AddAgent
          props={props}
          runtime={runtime}
          choices={choices}
          {...(requested ? { initial: requested } : {})}
          close={close}
        />
      )}
    </ListPage>
  );
}

type InspectorTab = "overview" | "instructions" | "runtime";

function AgentInspectorDrawer({
  inspector,
  initialTab,
  roster,
  props,
  runtime,
  destination,
  entry,
  canManageMachines,
  status,
  capabilities,
  connection,
  selectAgent,
  guardLocked,
  close,
}: {
  inspector: { machine: Machine; agent: Agent };
  initialTab: InspectorTab;
  roster: readonly { machine: Machine; agent: Agent }[];
  props: FleetProps;
  runtime: Runtime;
  destination: string;
  entry: ReturnType<typeof useSettingsEntry>;
  canManageMachines: boolean;
  status: {
    needsSetup: boolean;
    tone: "warning" | "success" | "accent" | "neutral";
    label: string;
  };
  capabilities: { readOnly: boolean; unverified: boolean };
  connection: Connection | undefined;
  selectAgent: (_id?: string) => void;
  guardLocked: boolean;
  close: () => void;
}) {
  const { t } = useLocale();
  const [tab, setTab] = useState(initialTab);
  const { machine, agent } = inspector;
  const { authority, scope, refresh } = runtime;
  const path = { ...scope, machine: machine.machine_id };
  const editSettings =
    (machine.owned_by_me || authority.organizationAdmin) &&
    authority.workspaceWrite;
  const effectiveHarness =
    agent.observed_runtime_state?.effective.harness ??
    agent.desired_runtime_config?.harness;
  const tabs: readonly { id: InspectorTab; label: string }[] = [
    { id: "overview", label: t("agents.tabOverview") },
    { id: "instructions", label: t("agents.tabInstructions") },
    { id: "runtime", label: t("agents.tabRuntimeAccess") },
  ];

  return (
    <div className="agent-inspector-drawer">
      <div className="agent-drawer-hero">
        <div className="row spread operation-wrap">
          <AgentIdentity
            agent={agent}
            secondary={<bdi>{machine.name}</bdi>}
            {...(roster.length > 1
              ? {
                  nameControl: (
                    <Select
                      aria-label={t("agents.selectAgent")}
                      value={agent.agent_id}
                      onValueChange={selectAgent}
                      disabled={guardLocked}
                    >
                      {roster.map((row) => (
                        <Option
                          value={row.agent.agent_id}
                          key={row.agent.agent_id}
                          description={<bdi>{row.machine.name}</bdi>}
                        >
                          {row.agent.name}
                        </Option>
                      ))}
                    </Select>
                  ),
                }
              : {})}
          />
          <div className="row operation-wrap">
            <Pill tone={status.tone}>{status.label}</Pill>
            <AgentMessage
              scope={scope}
              account={props.account}
              agent={agent}
              destination={destination}
              refresh={refresh}
              nextStep
              buttonVariant="secondary"
              isViewer={props.workspace.effective_role === "viewer"}
              {...capabilities}
            />
          </div>
        </div>
        <div
          className="surface-tabs drawer-tabs"
          role="tablist"
          aria-label={t("agents.agentDetails")}
        >
          {tabs.map((item) => (
            <button
              key={item.id}
              type="button"
              role="tab"
              id={`agent-tab-${item.id}`}
              aria-selected={tab === item.id}
              aria-controls={`agent-panel-${item.id}`}
              className="surface-tab"
              onClick={() => setTab(item.id)}
            >
              {item.label}
            </button>
          ))}
        </div>
      </div>

      <div className="agent-drawer-body">
        <div
          id="agent-panel-overview"
          role="tabpanel"
          aria-labelledby="agent-tab-overview"
          hidden={tab !== "overview"}
          className="stack"
        >
          <section className="agent-overview-card stack">
            <div className="row spread operation-wrap">
              <div className="row">
                {machine.kind === "local_daemon" ? (
                  <MachineMark />
                ) : connection ? (
                  <ProviderIcon kind={connection.provider_kind} />
                ) : (
                  <MachineMark />
                )}
                <div className="runtime-title">
                  <strong>
                    <bdi>{machine.name}</bdi>
                  </strong>
                  <small className="muted">
                    {machine.kind === "local_daemon" ? (
                      t("provider.local")
                    ) : connection ? (
                      <ProviderLabel kind={connection.provider_kind} />
                    ) : (
                      t("runtime.cloudSources")
                    )}
                    {effectiveHarness
                      ? ` · ${runtimeName(effectiveHarness)}`
                      : ""}
                  </small>
                </div>
              </div>
              {canManageMachines &&
                (machine.owned_by_me || authority.organizationAdmin) && (
                  <Link
                    className="button button--quiet button--sm"
                    to={buildPath(props, "machines", {
                      machine: machine.machine_id,
                      return: "agents",
                    })}
                    state={entry}
                  >
                    {t("runtime.manageMachines")}
                  </Link>
                )}
            </div>
            {authority.workspaceAdmin && (
              <div className="row spread agent-overview-footer">
                <span className="muted">{t("settings.dispatchGroups")}</span>
                <Link
                  className="button button--quiet button--sm"
                  to={buildPath(props, "dispatch-groups", {
                    machine: machine.machine_id,
                  })}
                  state={entry}
                >
                  {t("runtime.inspectGroups")}
                </Link>
              </div>
            )}
          </section>

          {status.needsSetup && (
            <div className="agent-connect-callout row spread operation-wrap">
              <span>
                {!agent.credential_active
                  ? t("runtime.noActiveCredential")
                  : t("runtime.messageUnverified")}
              </span>
              <Button
                variant="secondary"
                size="sm"
                onClick={() => setTab("runtime")}
              >
                {t("agents.configureBinding")}
              </Button>
            </div>
          )}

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
              harness={effectiveHarness}
            />
          )}
        </div>

        <div
          id="agent-panel-instructions"
          role="tabpanel"
          aria-labelledby="agent-tab-instructions"
          hidden={tab !== "instructions"}
          className="stack"
        >
          <InheritedMachineInstructionsSummary
            path={path}
            machineName={machine.name}
            workspaceName={props.workspace.name}
            editable={editSettings}
          />
          <SchedulingInstructions
            path={{ ...path, agent: agent.agent_id }}
            edit={editSettings}
            floatingSaveBar
            rows={7}
          />
        </div>

        <div
          id="agent-panel-runtime"
          role="tabpanel"
          aria-labelledby="agent-tab-runtime"
          hidden={tab !== "runtime"}
          className="stack"
        >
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
              foldersOwner={machine.owned_by_me}
              editLane={machine.owned_by_me && editSettings}
              floatingSaveBar
              includeInstructions={false}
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
        </div>
      </div>
    </div>
  );
}
