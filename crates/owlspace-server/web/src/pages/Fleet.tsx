import { useQueries, useQuery } from "@tanstack/react-query";
import { useCallback, useRef, useState, type ReactNode } from "react";
import { Link, useNavigate, useSearchParams } from "react-router";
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
  Icon,
  Pill,
  SegmentedControl,
  Select,
  SettingsCard,
  Skeleton,
} from "../components/ui";
import { ActionMenu } from "../components/ui/ActionMenu";
import { ConfirmAction, Time } from "../components/ui/Operations";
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
import { AddMachine } from "./fleet/AddMachine";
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

type FleetProps = WorkspaceProps & { account: string };
type Machine = Schema<"MachineRegistration">;
type Connection = Schema<"CloudConnection">;
type Agent = Schema<"AgentRegistration">;
type RuntimeConnection =
  | { id: string; name: string; source: "local"; machine: Machine }
  | { id: string; name: string; source: "cloud"; connection: Connection };

function buildPath(
  { tenancy, org, workspace }: WorkspaceProps,
  page: "connections" | "machines" | "agents",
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
  const { org, workspace, account } = props;
  const cloud = item.source === "cloud" ? item.connection : undefined;
  const local = item.source === "local" ? item.machine : undefined;
  const attached = runtime.isAttached(item.id);
  const knownAttachment = runtime.attached.isSuccess;
  const own = local?.owned_by_me ?? cloud?.owner_account_id === account;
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
    : !!local?.credential_active && (own || authority.organizationAdmin);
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
                to={buildPath(
                  props,
                  item.source === "local" ? "machines" : "connections",
                  { connection: item.id },
                )}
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
                  edit={own && authority.workspaceWrite}
                />
              )}
              <div className="row operation-wrap">
                {canAttach && (
                  <Button disabled={action.pending} onClick={attach}>
                    {t("fleet.attachToWorkspace")}
                  </Button>
                )}
                {own && authority.workspaceWrite && (
                  <Link
                    to={buildPath(props, "agents", {
                      connection: item.id,
                      add: "1",
                    })}
                  >
                    {t("runtime.addAgent")} →
                  </Link>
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

export function ConnectionsPage(
  props: FleetProps & { source: RuntimeConnection["source"] },
) {
  const { t } = useLocale();
  const { source } = props;
  const page = source === "local" ? "machines" : "connections";
  const runtime = useRuntime(props);
  const { authority, attached, cloud, registrations, connections, refresh } =
    runtime;
  const [params, setParams] = useSearchParams();
  const [adding, setAdding] = useState(false);
  const navigate = useNavigate();
  const selected = params.get("connection");
  const entries = connections.filter(
    (item) =>
      item.source === source &&
      (item.source === "cloud" ||
        item.machine.owned_by_me ||
        authority.organizationAdmin),
  );
  const ownMachines = entries.filter(
    (item) => item.source === "local" && item.machine.owned_by_me,
  );
  const pending =
    source === "local" ? registrations.isPending : !!cloud?.isPending;
  const detail = entries.find((item) => item.id === selected);
  const canAdd =
    source === "local" ? authority.machineEnroll : authority.organizationWrite;
  const title = t(
    source === "local" ? "settings.machines" : "settings.connections",
  );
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
  const addAgent =
    authority.workspaceWrite && authority.organizationMember
      ? (id: string) => {
          navigate(buildPath(props, "agents", { connection: id, add: "1" }));
        }
      : undefined;
  const list = (items: RuntimeConnection[]) => (
    <ul className="operation-list">
      {items.map((item) => (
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
  );
  return (
    <div className="operations-page runtime-page">
      {params.get("return") === "agents" &&
        (authority.workspaceMember || authority.organizationAdmin) && (
          <Link to={buildPath(props, "agents", { add: "1" })}>
            ← {t("runtime.goAgents")}
          </Link>
        )}
      {selected && (
        <Link className="runtime-back" to={buildPath(props, page)}>
          ← {title}
        </Link>
      )}
      <WorkspaceHeading title={detail?.name ?? title} detail={props.org.name}>
        {!selected && canAdd && (
          <Button variant="primary" onClick={() => setAdding(true)}>
            {t(
              source === "local"
                ? "runtime.addMachine"
                : "runtime.addConnection",
            )}
          </Button>
        )}
      </WorkspaceHeading>
      <ErrorState
        error={
          (source === "local" ? registrations.error : cloud?.error) ??
          attached.error
        }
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
      ) : source === "local" ? (
        <>
          <section className="operation-section runtime-section">
            <h2>{t("runtime.myMachines")}</h2>
            {ownMachines.length
              ? list(ownMachines)
              : !pending && (
                  <EmptyState
                    title={t("fleet.noMachines")}
                    detail={t("fleet.enrollAMachineFromYourTerminalThen")}
                  />
                )}
          </section>
          {authority.organizationAdmin && (
            <section className="operation-section runtime-section">
              <h2>{t("runtime.otherMachines")}</h2>
              {list(
                entries.filter(
                  ({ id }) => !ownMachines.some((machine) => machine.id === id),
                ),
              )}
            </section>
          )}
        </>
      ) : (
        <section className="operation-section runtime-section">
          {entries.length
            ? list(entries)
            : !pending && (
                <EmptyState
                  title={t("cloud.empty")}
                  detail={t("runtime.cloudEmptyHelp")}
                />
              )}
        </section>
      )}
      {canAdd &&
        (adding || params.get("setup") === "1") &&
        (source === "local" ? (
          <AddMachine
            {...props}
            close={close}
            refresh={refresh}
            machines={ownMachines.flatMap((item) =>
              item.source === "local" && item.machine.credential_active
                ? [
                    {
                      id: item.id,
                      name: item.name,
                      attached: runtime.isAttached(item.id),
                    },
                  ]
                : [],
            )}
            {...(authority.workspaceWrite && attached.isSuccess
              ? {
                  reviewAttachment: (id: string) => {
                    close();
                    navigate(buildPath(props, "machines", { connection: id }));
                  },
                }
              : {})}
            {...(addAgent ? { addAgent } : {})}
          />
        ) : (
          <AddConnection
            {...props}
            close={close}
            changed={() => void refresh()}
            attachedWorkspaces={async (id, workspaceIds) => {
              try {
                const verified = await Promise.all(
                  workspaceIds.map(async (workspace) => {
                    const options = workspaceMachineOptions({
                      org: props.org.organization_id,
                      workspace,
                    });
                    const data = await queryClient.fetchQuery(options);
                    if (data.some((machine) => machine.machine_id === id))
                      return props.org.workspaces.find(
                        (item) => item.workspace_id === workspace,
                      )?.name;
                  }),
                );
                return verified.filter(
                  (name): name is string => name !== undefined,
                );
              } catch {
                return undefined;
              }
            }}
            {...(addAgent ? { addAgent } : {})}
          />
        ))}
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
                    to={buildPath(
                      props,
                      kind === "cloud" ? "connections" : "machines",
                      { setup: "1", return: "agents" },
                    )}
                  >
                    {t(
                      kind === "cloud"
                        ? "runtime.addConnection"
                        : "runtime.addMachine",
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

export function AgentsPage(props: FleetProps) {
  const { t } = useLocale();
  const runtime = useRuntime(props);
  const { scope, authority, attached, connections, refresh } = runtime;
  const [params, setParams] = useSearchParams();
  const [adding, setAdding] = useState(false);
  const groups = authority.workspaceAdmin && params.get("tab") === "groups";
  const selected = params.get("connection") ?? "";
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
        item.connection.owner_account_id === props.account
      : item.machine.owned_by_me && item.machine.credential_active,
  );
  const busy =
    attached.isPending || registrations.some((result) => result.isPending);
  const error =
    attached.error ?? registrations.find((result) => result.isError)?.error;
  const canLink = authority.organizationAdmin;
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
          {authority.organizationMember && (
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
                        entry ? (
                          <Link
                            to={buildPath(props, "machines", {
                              connection: machine.machine_id,
                            })}
                          >
                            {machine.name}
                          </Link>
                        ) : (
                          <bdi>{machine.name}</bdi>
                        )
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
