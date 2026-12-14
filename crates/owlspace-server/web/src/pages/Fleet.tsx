import { useQueries, useQuery } from "@tanstack/react-query";
import { useCallback, useRef, useState, type ReactNode } from "react";
import { Link, useSearchParams } from "react-router";
import {
  canReadCloudBinding,
  cloudAgentCapabilities,
  workspaceCapabilities,
} from "../api/capabilities";
import { attachMachine } from "../api/cloud";
import { organizationCloudQueries } from "../api/runtime-authority";
import {
  api,
  ensureOk,
  queryClient,
  required,
  type Schema,
} from "../api/session";
import { readable } from "../api/workspace";
import { workspaceMachineOptions } from "../components/ProjectPicker";
import {
  Button,
  Dialog,
  EmptyState,
  ErrorState,
  Icon,
  Pill,
  SegmentedControl,
  Select,
  Skeleton,
} from "../components/ui";
import { useAction } from "../components/ui/action";
import { codeLabel } from "../i18n/labels";
import { useLocale } from "../i18n/provider";
import { settingsPath } from "../routes";
import { CloudAgentSetup, cloudBindingOptions } from "./cloud/CloudAgents";
import { cloudConnectionsOptions } from "./cloud/Connections";
import { ProviderIcon, ProviderLabel } from "./cloud/providers";
import { AgentRow, machineBindingOptions, RegisterAgent } from "./fleet/Agents";
import { DispatchGroups } from "./fleet/Groups";
import { AgentIdentity, MachineMark } from "./fleet/Runtime";
import { WorkspaceHeading, type WorkspaceProps } from "./Workspace";

export type FleetProps = WorkspaceProps & { account: string };
type Machine = Schema<"MachineRegistration">;
type Connection = Schema<"CloudConnection">;
type Agent = Schema<"AgentRegistration">;
type RuntimeConnection =
  | { id: string; name: string; source: "local"; machine: Machine }
  | { id: string; name: string; source: "cloud"; connection: Connection };

export function buildPath(
  { tenancy, org, workspace }: WorkspaceProps,
  page: "machines" | "agents",
  filter: Record<string, string> = {},
) {
  const path = settingsPath(tenancy, org, workspace, page);
  const params = new URLSearchParams(filter).toString();
  return params ? `${path}?${params}` : path;
}

export function useRuntime({ org, workspace, account }: FleetProps) {
  const authority = workspaceCapabilities(org, workspace);
  const scope = { org: org.organization_id, workspace: workspace.workspace_id };
  const registrations = useQuery({
    // Org admins see more registrations than Members even within the same session.
    queryKey: [
      "organization-machines",
      scope.org,
      authority.organizationAdmin,
      account,
    ],
    enabled: authority.organizationMember,
    queryFn: async ({ signal }) =>
      required(
        await api.GET("/api/browser/organizations/{org}/machines", {
          params: { path: { org: scope.org } },
          signal,
        }),
      ),
  });
  const cloudQueries = organizationCloudQueries(
    authority.organizationAdmin,
    () => cloudConnectionsOptions(scope.org),
  );
  const [cloud] = useQueries({ queries: cloudQueries });
  const attached = useQuery({
    ...workspaceMachineOptions(scope),
    enabled: authority.workspaceMember || authority.organizationAdmin,
  });
  const machines = authority.organizationMember
    ? (readable(registrations) ?? [])
    : [];
  const connections: RuntimeConnection[] = [
    ...machines
      .filter((machine) => machine.kind === "local_daemon")
      .map((machine) => ({
        id: machine.machine_id,
        name: machine.name,
        source: "local" as const,
        machine,
      })),
    ...((cloud && readable(cloud)) ?? []).map((connection) => ({
      id: connection.machine_id,
      name: connection.name,
      source: "cloud" as const,
      connection,
    })),
  ];
  async function refresh() {
    await Promise.all([
      queryClient.invalidateQueries({
        queryKey: ["workspace-machines", scope.org],
      }),
      queryClient.invalidateQueries({
        queryKey: ["organization-machines", scope.org],
      }),
      queryClient.invalidateQueries({
        queryKey: ["cloud-connections", scope.org],
      }),
      queryClient.invalidateQueries({
        queryKey: ["machine-binding", { org: scope.org }],
      }),
      queryClient.invalidateQueries({
        predicate: ({ queryKey }) =>
          queryKey[0] === "cloud-binding" && queryKey[1] === scope.org,
      }),
    ]);
  }
  return {
    authority,
    scope,
    registrations,
    cloud,
    attached,
    machines,
    connections,
    refresh,
    isAttached: (id: string) =>
      readable(attached)?.some((item) => item.machine_id === id) ?? false,
  };
}

export type Runtime = ReturnType<typeof useRuntime>;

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
            to={buildPath(props, "machines", { machine: machine.machine_id })}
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
  const action = useAction();
  const [id, setId] = useState(initial);
  const [justAttached, setJustAttached] = useState<string>();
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
  const attached =
    !!choice && (runtime.isAttached(choice.id) || justAttached === choice.id);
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
      dismissible={!locked && !action.pending}
    >
      {choice ? (
        attached ? (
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
            />
          )
        ) : (
          shell(
            <>
              <p>{t("fleet.attachToWorkspace")}</p>
              <Button
                variant="primary"
                disabled={action.pending || !runtime.attached.isSuccess}
                onClick={() =>
                  void action.run(async () => {
                    ensureOk(
                      (
                        await api.PUT(attachMachine, {
                          params: { path: { ...scope, machine: choice.id } },
                        })
                      ).response,
                    );
                    setJustAttached(choice.id);
                    void runtime.refresh();
                  })
                }
              >
                {t("fleet.attachToWorkspace")}
              </Button>
              <ErrorState error={action.error} />
            </>,
            { close, locked: action.pending },
          )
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
                    <span className="row">
                      <Pill>
                        {t(
                          runtime.isAttached(item.id)
                            ? "runtime.workspaceAttached"
                            : "fleet.notAttached",
                        )}
                      </Pill>
                      <Icon className="agent-source-arrow" name="chevron" />
                    </span>
                  </button>
                ))}
                {!items.length && (
                  <Link
                    to={buildPath(props, "machines", {
                      setup: kind,
                      return: "agents",
                    })}
                  >
                    {t("runtime.addMachine")} →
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

export function AgentsPage(props: FleetProps) {
  const { t } = useLocale();
  const runtime = useRuntime(props);
  const { scope, authority, attached, connections, refresh } = runtime;
  const [params, setParams] = useSearchParams();
  const [adding, setAdding] = useState(false);
  const groups = authority.workspaceAdmin && params.get("tab") === "groups";
  const selected = params.get("machine") ?? params.get("connection") ?? "";
  const eligible = authority.organizationMember && authority.workspaceWrite;
  const options = (readable(attached) ?? []).map((machine) => ({
    value: machine.machine_id,
    label: machine.name,
    group: t(
      machine.kind === "managed_service"
        ? "runtime.cloudSources"
        : "runtime.localSources",
    ),
  }));
  const visible = groups
    ? []
    : (readable(attached) ?? []).filter(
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
        runtime.isAttached(item.id) &&
        item.connection.owner_account_id === props.account
      : item.machine.owned_by_me && item.machine.credential_active,
  );
  const busy =
    attached.isPending || registrations.some((result) => result.isPending);
  const error =
    attached.error ?? registrations.find((result) => result.isError)?.error;
  const canLink = authority.workspaceMember || authority.organizationAdmin;
  return (
    <div className="operations-page runtime-page">
      <WorkspaceHeading
        title={t("settings.agents")}
        detail={props.workspace.name}
      >
        <div className="row operation-wrap">
          {canLink && (
            <Link to={buildPath(props, "machines")}>
              {t("settings.machines")} →
            </Link>
          )}
          {eligible && !groups && (
            <Button variant="primary" onClick={() => setAdding(true)}>
              {t("runtime.addAgent")}
            </Button>
          )}
        </div>
      </WorkspaceHeading>
      {authority.workspaceAdmin && (
        <SegmentedControl
          label={t("settings.runtime")}
          value={groups ? "groups" : "agents"}
          onChange={(value) =>
            setParams(value === "groups" ? { tab: "groups" } : {})
          }
          options={[
            { value: "agents", label: t("settings.agents") },
            { value: "groups", label: t("runtime.dispatchGroups") },
          ]}
        />
      )}
      {groups ? (
        <DispatchGroups
          scope={scope}
          editable={authority.workspaceWrite}
          machines={readable(attached) ?? []}
        />
      ) : (
        <>
          {options.length > 0 && (
            <Select
              aria-label={t("runtime.chooseMachineLabel")}
              controlSize="md"
              value={selected}
              onValueChange={(id) => setParams(id ? { machine: id } : {})}
              options={[
                { value: "", label: t("runtime.allSources") },
                ...options,
              ]}
            />
          )}
          <ErrorState error={error} again={() => void refresh()} />
          {busy && <Skeleton label={t("fleet.loadingAgents")} />}
          {!busy &&
            !error &&
            registrations.every((result) => !result.data?.agents.length) && (
              <EmptyState
                title={t("cloud.noAgents")}
                detail={t(
                  eligible
                    ? "runtime.noAgentsHelp"
                    : "runtime.noAgentsReadOnly",
                )}
              >
                {canLink && (
                  <Link to={buildPath(props, "machines")}>
                    {t("settings.machines")} →
                  </Link>
                )}
              </EmptyState>
            )}
          <ul className="operation-list runtime-section">
            {visible.flatMap((machine, index) => {
              const result = registrations[index];
              const owns = machine.owned_by_me;
              const entry = connections.find(
                (item) => item.id === machine.machine_id,
              );
              return ((result && readable(result)?.agents) ?? []).map(
                (agent) =>
                  machine.kind === "managed_service" ? (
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
                          to={buildPath(props, "machines", {
                            machine: machine.machine_id,
                          })}
                        >
                          <bdi>{machine.name}</bdi>
                        </Link>
                      }
                      reconnect={
                        owns &&
                        machine.credential_active &&
                        authority.organizationMember &&
                        authority.workspaceWrite
                      }
                      edit={
                        (owns || authority.organizationAdmin) &&
                        authority.workspaceWrite
                      }
                      cleanup={
                        (owns || authority.organizationAdmin) &&
                        props.workspace.lifecycle !== "deleted" &&
                        (authority.workspaceMember ||
                          authority.organizationAdmin)
                      }
                      refresh={refresh}
                    />
                  ),
              );
            })}
          </ul>
        </>
      )}
      {eligible &&
        (adding ||
          (params.get("add") === "1" &&
            !runtime.registrations.isPending &&
            !runtime.cloud?.isPending)) && (
          <AddAgent
            props={props}
            runtime={runtime}
            choices={choices}
            initial={selected}
            close={() => {
              setAdding(false);
              if (params.has("add"))
                setParams(
                  (previous) => {
                    previous.delete("add");
                    return previous;
                  },
                  { replace: true },
                );
            }}
          />
        )}
    </div>
  );
}
