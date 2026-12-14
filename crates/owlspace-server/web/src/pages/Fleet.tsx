import { useQueries, useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { Link, useSearchParams } from "react-router";
import {
  canReadCloudBinding,
  cloudAgentCapabilities,
  workspaceCapabilities,
} from "../api/capabilities";
import { attachMachine, cloudOrg } from "../api/cloud";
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
  Field,
  Pill,
  SegmentedControl,
  Select,
  SettingsCard,
  Skeleton,
} from "../components/ui";
import { ActionMenu } from "../components/ui/ActionMenu";
import {
  ConfirmAction,
  Time,
  type AuthModes,
} from "../components/ui/Operations";
import { useAction } from "../components/ui/action";
import { codeLabel } from "../i18n/labels";
import { useLocale } from "../i18n/provider";
import { settingsPath } from "../routes";
import { Catalog } from "./cloud/Catalog";
import { CloudAgentSetup, cloudBindingOptions } from "./cloud/CloudAgents";
import { CloudWebhook } from "./cloud/CloudWebhook";
import { ConnectionForm } from "./cloud/ConnectionForms";
import {
  cloudConnectionsOptions,
  updateCloudConnection,
} from "./cloud/Connections";
import { ProviderIcon, ProviderLabel } from "./cloud/providers";
import { AddConnection } from "./fleet/AddConnection";
import {
  AgentRow,
  machineBindingOptions,
  RegisterAgent,
  SchedulingInstructions,
} from "./fleet/Agents";
import { DispatchGroups } from "./fleet/Groups";
import { AgentIdentity, MachineMark, ObservedHarnesses } from "./fleet/Runtime";
import { WorkspaceHeading, type WorkspaceProps } from "./Workspace";

type FleetProps = WorkspaceProps & { modes: AuthModes; account: string };
type Machine = Schema<"MachineRegistration">;
type Connection = Schema<"CloudConnection">;
type Agent = Schema<"AgentRegistration">;
type Filter = "all" | "local" | "cloud";
type RuntimeConnection =
  | { id: string; name: string; source: "local"; machine: Machine }
  | { id: string; name: string; source: "cloud"; connection: Connection };

function buildPath(
  { tenancy, org, workspace }: WorkspaceProps,
  page: "connections" | "agents",
  filter: Record<string, string> = {},
) {
  const path = settingsPath(tenancy, org, workspace, page);
  const params = new URLSearchParams(filter).toString();
  return params ? `${path}?${params}` : path;
}

function useRuntime({ org, workspace, account }: FleetProps) {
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
  const cloudQueries: ReturnType<typeof cloudConnectionsOptions>[] =
    authority.organizationAdmin ? [cloudConnectionsOptions(scope.org)] : [];
  const [cloud] = useQueries({ queries: cloudQueries });
  const attached = useQuery(workspaceMachineOptions(scope));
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
      attached.refetch(),
      ...(authority.organizationMember ? [registrations.refetch()] : []),
      ...(cloud ? [cloud.refetch()] : []),
      queryClient.invalidateQueries({ queryKey: ["machine-binding", scope] }),
      queryClient.invalidateQueries({
        predicate: ({ queryKey }) =>
          queryKey[0] === "cloud-binding" &&
          queryKey[1] === scope.org &&
          queryKey[3] === scope.workspace,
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

type Runtime = ReturnType<typeof useRuntime>;

function ConnectionItem({
  item,
  runtime,
  props,
  detail,
}: {
  item: RuntimeConnection;
  runtime: Runtime;
  props: FleetProps;
  detail: boolean;
}) {
  const { t } = useLocale();
  const { authority, scope, refresh } = runtime;
  const { org, workspace, modes, account } = props;
  const cloud = item.source === "cloud" ? item.connection : undefined;
  const local = item.source === "local" ? item.machine : undefined;
  const attached = runtime.isAttached(item.id);
  const knownAttachment = runtime.attached.isSuccess;
  const own = !cloud || cloud.owner_account_id === account;
  const canAttach =
    knownAttachment &&
    !attached &&
    own &&
    authority.workspaceWrite &&
    local?.credential_active !== false;
  const canDetach =
    knownAttachment &&
    attached &&
    (own || authority.organizationAdmin) &&
    workspace.lifecycle !== "deleted";
  const canDisconnect = cloud
    ? authority.organizationWrite
    : !!local?.credential_active;
  const machine = { ...scope, machine: item.id };
  const path = { org: scope.org, machine_id: item.id };
  const [confirm, setConfirm] = useState<"detach" | "disconnect">();
  const [edit, setEdit] = useState(false);
  const [tab, setTab] = useState<"overview" | "catalog" | "webhook">(
    "overview",
  );
  const action = useAction();
  const status = local
    ? local.credential_active
      ? "fleet.presenceUnknown"
      : "cloud.revoked"
    : cloud?.api_key_configured
      ? "cloud.configured"
      : "runtime.notConfigured";
  const attach = () =>
    void action.run(async () => {
      ensureOk(
        (await api.PUT(attachMachine, { params: { path: machine } })).response,
      );
      await refresh();
    });
  const actions = (canAttach ||
    canDetach ||
    canDisconnect ||
    (cloud && authority.organizationWrite)) && (
    <ActionMenu label={t("runtime.connectionActions", { name: item.name })}>
      {cloud && authority.organizationWrite && (
        <Button variant="quiet" onClick={() => setEdit(true)}>
          {t("cloud.edit")}
        </Button>
      )}
      {canAttach && (
        <Button variant="quiet" disabled={action.pending} onClick={attach}>
          {t("fleet.attachToWorkspace")}
        </Button>
      )}
      {canDetach && (
        <Button variant="quiet" onClick={() => setConfirm("detach")}>
          {t("cloud.detach")}
        </Button>
      )}
      {canDisconnect && (
        <Button variant="quiet-danger" onClick={() => setConfirm("disconnect")}>
          {t(cloud ? "cloud.disconnect" : "cloud.revoke")}
        </Button>
      )}
    </ActionMenu>
  );
  const summary = (
    <div className="runtime-row">
      <div className="row runtime-name">
        {cloud ? <ProviderIcon kind={cloud.provider_kind} /> : <MachineMark />}
        <div className="runtime-title">
          <strong>
            {detail ? (
              <bdi>{item.name}</bdi>
            ) : (
              <Link
                to={buildPath(props, "connections", { connection: item.id })}
              >
                <bdi>{item.name}</bdi>
              </Link>
            )}
          </strong>
          <small className="muted">
            {cloud ? (
              <ProviderLabel kind={cloud.provider_kind} />
            ) : (
              t("provider.local")
            )}
            {" · "}
            {knownAttachment
              ? attached
                ? workspace.name
                : t("fleet.notAttached")
              : t("runtime.attachmentUnknown")}
          </small>
        </div>
      </div>
      <div className="runtime-state">
        <Pill tone={local?.credential_active === false ? "warning" : "neutral"}>
          {t(status)}
        </Pill>
        {cloud?.catalog_refreshed_at && !detail && (
          <small className="muted">
            <Time value={cloud.catalog_refreshed_at} />
          </small>
        )}
      </div>
      {actions}
    </div>
  );
  return (
    <>
      {summary}
      <ErrorState error={action.error} />
      {detail && (
        <>
          {cloud && (
            <SegmentedControl
              label={t("cloud.detail")}
              value={tab}
              onChange={setTab}
              options={[
                { value: "overview", label: t("runtime.overview") },
                { value: "catalog", label: t("cloud.catalog") },
                { value: "webhook", label: t("cloud.webhook") },
              ]}
            />
          )}
          {tab === "overview" && (
            <SettingsCard title={t("runtime.overview")}>
              {cloud && (
                <p className="muted">
                  <bdi>{cloud.base_url}</bdi>
                  {cloud.external_scope_id && (
                    <>
                      {" "}
                      · <bdi>{cloud.external_scope_id}</bdi>
                    </>
                  )}
                </p>
              )}
              {local && (
                <ObservedHarnesses
                  observed={local.observed_runtime_capabilities}
                />
              )}
              {local && attached && (
                <SchedulingInstructions
                  path={machine}
                  edit={authority.workspaceWrite}
                />
              )}
              <div className="row operation-wrap">
                {canAttach && (
                  <Button disabled={action.pending} onClick={attach}>
                    {t("fleet.attachToWorkspace")}
                  </Button>
                )}
                {(authority.workspaceMember || authority.organizationAdmin) && (
                  <Link
                    to={buildPath(props, "agents", { connection: item.id })}
                  >
                    {t("runtime.goAgents")} →
                  </Link>
                )}
              </div>
            </SettingsCard>
          )}
          {cloud && tab === "catalog" && (
            <Catalog path={path} writable={authority.organizationWrite} />
          )}
          {cloud && tab === "webhook" && (
            <CloudWebhook
              path={path}
              modes={modes}
              writable={authority.organizationWrite}
              changed={() => void refresh()}
            />
          )}
        </>
      )}
      {cloud && edit && authority.organizationWrite && (
        <ConnectionForm
          org={org}
          kind={cloud.provider_kind}
          connection={cloud}
          modes={modes}
          close={() => setEdit(false)}
          done={(result, rotated) => {
            updateCloudConnection(scope.org, result, rotated);
            setEdit(false);
            void refresh();
          }}
        />
      )}
      {confirm && (
        <ConfirmAction
          title={t(
            confirm === "detach"
              ? "connections.detachFromThisWorkspace"
              : cloud
                ? "connections.disconnectCloudService"
                : "fleet.revokeMachineCredential",
          )}
          label={t(
            confirm === "detach"
              ? "cloud.detach"
              : cloud
                ? "cloud.disconnect"
                : "cloud.revoke",
          )}
          detail={
            confirm === "detach"
              ? cloud
                ? t(
                    "connections.detachingRevokesThisWorkspaceSAgentCredentials",
                  )
                : t("fleet.machineDetachWarning", {
                    name: item.name,
                    workspace: workspace.name,
                  })
              : cloud
                ? t(
                    "connections.disconnectingAffectsTheEntireOrganizationAndRevokes",
                  )
                : t("fleet.machineRevokeWarning", { name: item.name })
          }
          close={() => setConfirm(undefined)}
          perform={async () => {
            ensureOk(
              (confirm === "detach"
                ? await api.DELETE(attachMachine, { params: { path: machine } })
                : cloud
                  ? await api.DELETE(`${cloudOrg}/connections/{machine_id}`, {
                      params: { path },
                    })
                  : await api.DELETE(
                      "/api/browser/organizations/{org}/machines/{machine}/credential",
                      {
                        params: { path: { org: scope.org, machine: item.id } },
                      },
                    )
              ).response,
            );
            await refresh();
          }}
        />
      )}
    </>
  );
}

export function ConnectionsPage(props: FleetProps) {
  const { t } = useLocale();
  const runtime = useRuntime(props);
  const { authority, attached, cloud, registrations, connections, refresh } =
    runtime;
  const [params, setParams] = useSearchParams();
  const [adding, setAdding] = useState(false);
  const selected = params.get("connection");
  const requested = params.get("type");
  const filter: Filter = authority.organizationAdmin
    ? requested === "cloud" || requested === "local"
      ? requested
      : "all"
    : "local";
  const pending = registrations.isPending || !!cloud?.isPending;
  const detail = connections.find((item) => item.id === selected);
  const close = () => {
    setAdding(false);
    if (params.has("setup"))
      setParams(
        (previous) => {
          previous.delete("setup");
          return previous;
        },
        { replace: true },
      );
    void refresh();
  };
  return (
    <div className="operations-page runtime-page">
      {params.get("return") === "agents" &&
        (authority.workspaceMember || authority.organizationAdmin) && (
          <Link to={buildPath(props, "agents", { add: "1" })}>
            ← {t("runtime.goAgents")}
          </Link>
        )}
      {selected && (
        <Link className="runtime-back" to={buildPath(props, "connections")}>
          ← {t("settings.connections")}
        </Link>
      )}
      <WorkspaceHeading
        title={detail?.name ?? t("settings.connections")}
        detail={props.org.name}
      >
        {!selected && authority.machineEnroll && (
          <Button variant="primary" onClick={() => setAdding(true)}>
            {t("runtime.addConnection")}
          </Button>
        )}
      </WorkspaceHeading>
      {!selected && authority.organizationAdmin && (
        <SegmentedControl
          label={t("runtime.source")}
          value={filter}
          onChange={(value) =>
            setParams(value === "all" ? {} : { type: value })
          }
          options={[
            { value: "all", label: t("runtime.all") },
            { value: "local", label: t("runtime.local") },
            { value: "cloud", label: t("runtime.cloud") },
          ]}
        />
      )}
      <ErrorState
        error={registrations.error ?? cloud?.error ?? attached.error}
        again={() => void refresh()}
      />
      {pending && !detail && <Skeleton label={t("fleet.loadingMachines")} />}
      {detail ? (
        <ConnectionItem
          key={detail.id}
          item={detail}
          props={props}
          runtime={runtime}
          detail
        />
      ) : selected ? (
        !pending && (
          <EmptyState
            title={t("runtime.connectionUnavailable")}
            detail={t("runtime.connectionUnavailableNote")}
          />
        )
      ) : (
        (filter === "all" ? (["local", "cloud"] as const) : [filter]).map(
          (source) => {
            const entries = connections.filter(
              (item) => item.source === source,
            );
            return (
              <section
                className="operation-section runtime-section"
                key={source}
              >
                <h2>
                  {t(source === "local" ? "runtime.local" : "runtime.cloud")}{" "}
                  {entries.length > 0 && (
                    <small className="muted">{entries.length}</small>
                  )}
                </h2>
                {entries.length ? (
                  <ul className="operation-list">
                    {entries.map((item) => (
                      <li key={item.id}>
                        <ConnectionItem
                          item={item}
                          props={props}
                          runtime={runtime}
                          detail={false}
                        />
                      </li>
                    ))}
                  </ul>
                ) : (
                  !pending && (
                    <EmptyState
                      title={t(
                        source === "local" ? "fleet.noMachines" : "cloud.empty",
                      )}
                      detail={t(
                        source === "local"
                          ? "fleet.enrollAMachineFromYourTerminalThen"
                          : "runtime.cloudEmptyHelp",
                      )}
                    />
                  )
                )}
              </section>
            );
          },
        )
      )}
      {authority.machineEnroll && (adding || params.get("setup") === "1") && (
        <AddConnection
          {...props}
          initial={filter === "cloud" ? "cloud" : "local"}
          close={close}
          changed={() => void refresh()}
          show={(id) => {
            setAdding(false);
            setParams(
              params.get("return") === "agents"
                ? { connection: id, return: "agents" }
                : { connection: id },
            );
          }}
        />
      )}
    </div>
  );
}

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
    : !authority.organizationAdmin &&
      runtime.machines.some(
        (record) => record.machine_id === machine.machine_id,
      );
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
          connection ? (
            <Link
              to={buildPath(props, "connections", {
                connection: machine.machine_id,
              })}
            >
              {connection.name}
            </Link>
          ) : (
            <bdi>{machine.name}</bdi>
          )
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
          modes={props.modes}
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
  const [id, setId] = useState(
    initial || (choices.length === 1 ? choices[0]?.id : undefined),
  );
  const choice = choices.find((item) => item.id === id);
  const [justAttached, setJustAttached] = useState<string>();
  const { scope, authority } = runtime;
  if (choice && (runtime.isAttached(choice.id) || justAttached === choice.id)) {
    if (choice.source === "local")
      return (
        <RegisterAgent
          path={{ ...scope, machine: choice.id }}
          machine={choice.name}
          observed={choice.machine.observed_runtime_capabilities}
          modes={props.modes}
          close={close}
          refresh={() => void runtime.refresh()}
        />
      );
    return (
      <CloudAgentSetup
        scope={scope}
        machine={choice.id}
        modes={props.modes}
        mayWrite
        canReadBinding={false}
        catalogAccess={authority.organizationAdmin}
        canCleanup={false}
        canUnbind={false}
        credentialChanged={() => {}}
        close={close}
        refresh={() => void runtime.refresh()}
      />
    );
  }
  return (
    <Dialog
      open
      title={t("runtime.addAgent")}
      close={close}
      dismissible={!action.pending}
    >
      <p>
        {t(
          choices.length ? "runtime.chooseConnection" : "runtime.noConnection",
        )}
      </p>
      {choices.length ? (
        <>
          <Field label={t("settings.connections")}>
            <Select
              value={choice?.id ?? ""}
              onValueChange={setId}
              disabled={action.pending}
              options={choices.map((item) => ({
                value: item.id,
                label: item.name,
              }))}
            />
          </Field>
          {choice && (
            <Button
              variant="primary"
              disabled={action.pending || runtime.attached.isPending}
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
          )}
          <ErrorState error={action.error} />
        </>
      ) : (
        <Link
          to={buildPath(props, "connections", { setup: "1", return: "agents" })}
        >
          {t("runtime.goConnections")} →
        </Link>
      )}
    </Dialog>
  );
}

export function AgentsPage(props: FleetProps) {
  const { t } = useLocale();
  const runtime = useRuntime(props);
  const { scope, authority, attached, connections, machines, refresh } =
    runtime;
  const [params, setParams] = useSearchParams();
  const [adding, setAdding] = useState(false);
  const groups = authority.workspaceAdmin && params.get("tab") === "groups";
  const selected = params.get("connection") ?? "";
  const eligible = authority.organizationMember && authority.workspaceWrite;
  const options = (readable(attached) ?? []).map((machine) => ({
    value: machine.machine_id,
    label: machine.name,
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
        item.connection.owner_account_id === props.account
      : item.machine.credential_active,
  );
  const busy =
    attached.isPending || registrations.some((result) => result.isPending);
  const error =
    attached.error ?? registrations.find((result) => result.isError)?.error;
  const canLink = authority.organizationMember;
  return (
    <div className="operations-page runtime-page">
      <WorkspaceHeading
        title={t("settings.agents")}
        detail={props.workspace.name}
      >
        <div className="row operation-wrap">
          {canLink && (
            <Link to={buildPath(props, "connections")}>
              {t("runtime.goConnections")} →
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
              aria-label={t("runtime.source")}
              controlSize="md"
              value={selected}
              onValueChange={(id) => setParams(id ? { connection: id } : {})}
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
                  <Link to={buildPath(props, "connections")}>
                    {t("runtime.goConnections")} →
                  </Link>
                )}
              </EmptyState>
            )}
          <ul className="operation-list runtime-section">
            {visible.flatMap((machine, index) => {
              const result = registrations[index];
              const owns = machines.some(
                (record) => record.machine_id === machine.machine_id,
              );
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
                        entry ? (
                          <Link
                            to={buildPath(props, "connections", {
                              connection: machine.machine_id,
                            })}
                          >
                            {machine.name}
                          </Link>
                        ) : (
                          <bdi>{machine.name}</bdi>
                        )
                      }
                      edit={owns && authority.workspaceWrite}
                      cleanup={
                        owns &&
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
