import { useQueries } from "@tanstack/react-query";
import { useCallback, useRef, useState } from "react";
import { Link, useNavigate, useSearchParams } from "react-router";
import { workspaceCapabilities } from "../api/capabilities";
import { attachMachine, cloudOrg } from "../api/cloud";
import { availableHarnesses } from "../api/runtime-commands";
import { api, ensureOk, required, type Schema } from "../api/session";
import { readable } from "../api/workspace";
import {
  Button,
  EmptyState,
  ErrorState,
  Pill,
  SegmentedControl,
  SettingsCard,
  SettingRow,
  Skeleton,
  ToggleSwitch,
} from "../components/ui";
import { ActionMenu } from "../components/ui/ActionMenu";
import { ConfirmAction } from "../components/ui/Operations";
import { useLocale } from "../i18n/provider";
import type { Workspace } from "../routes";
import { buildPath, useRuntime, type FleetProps, type Runtime } from "./Fleet";
import { Catalog } from "./cloud/Catalog";
import { CloudWebhook } from "./cloud/CloudWebhook";
import { ConnectionForm } from "./cloud/ConnectionForms";
import { updateCloudConnection } from "./cloud/Connections";
import { ProviderIcon, ProviderLabel } from "./cloud/providers";
import { AddMachine } from "./fleet/AddMachine";
import { machineBindingOptions, SchedulingInstructions } from "./fleet/Agents";
import { MachineMark, ObservedHarnesses } from "./fleet/Runtime";
import { WorkspaceHeading } from "./Workspace";

type Registration = Schema<"MachineRegistration">;
type Cloud = Schema<"CloudConnection">;
type Machine = {
  id: string;
  name: string;
  own: boolean;
  kind: "local" | "cloud";
  workspaceIds: readonly string[];
  attached: boolean;
  shared: boolean;
  provider?: Schema<"CloudProviderKind"> | null;
  registration?: Registration;
  cloud?: Cloud;
};

function localMachine(registration: Registration, attached: boolean): Machine {
  return {
    id: registration.machine_id,
    name: registration.name,
    kind: "local",
    own: registration.owned_by_me,
    workspaceIds: registration.workspace_ids,
    attached,
    shared: false,
    registration,
  };
}

function cloudMachine(
  connection: Cloud,
  attached: boolean,
  account: string,
): Machine {
  return {
    id: connection.machine_id,
    name: connection.name,
    kind: "cloud",
    own: connection.owner_account_id === account,
    workspaceIds: connection.workspace_ids,
    attached,
    shared: connection.workspace_scope === "all_workspaces",
    provider: connection.provider_kind,
    cloud: connection,
  };
}

function attachmentPermissions(
  item: Machine,
  props: FleetProps,
  workspace: Workspace,
  attached: boolean,
) {
  const access = workspaceCapabilities(props.org, workspace);
  return attached
    ? workspace.lifecycle !== "deleted" &&
        (item.own || access.organizationAdmin) &&
        (access.workspaceMember || access.organizationAdmin)
    : item.own &&
        access.organizationMember &&
        (item.kind !== "local" || !!item.registration?.credential_active) &&
        // An Org Admin may write even without a joined workspace principal, but not into an archived workspace.
        (access.workspaceWrite ||
          (access.organizationWrite && workspace.lifecycle === "active"));
}

async function changeAttachment(
  props: FleetProps,
  workspace: Workspace,
  item: Machine,
  enabled: boolean,
) {
  const path = {
    org: props.org.organization_id,
    workspace: workspace.workspace_id,
    machine: item.id,
  };
  const result = enabled
    ? await api.PUT(attachMachine, { params: { path } })
    : await api.DELETE(attachMachine, { params: { path } });
  ensureOk(result.response);
}

function DetachConfirmation({
  item,
  workspace,
  close,
  perform,
}: {
  item: Machine;
  workspace: Workspace;
  close: () => void;
  perform: () => Promise<void>;
}) {
  const { t } = useLocale();
  return (
    <ConfirmAction
      title={t("connections.detachFromThisWorkspace")}
      label={t("cloud.detach")}
      detail={t("fleet.machineDetachWarning", {
        name: item.name,
        workspace: workspace.name,
      })}
      close={close}
      perform={perform}
    />
  );
}

type MachineLock = {
  pending: boolean;
  error: unknown;
  run: (_work: () => Promise<void>, _rethrow?: boolean) => Promise<void>;
};

function WorkspaceToggle({
  props,
  item,
  workspace,
  attached,
  locked,
  machineLock,
  refresh,
  label,
}: {
  props: FleetProps;
  item: Machine;
  workspace: Workspace;
  attached: boolean;
  locked?: boolean;
  machineLock: MachineLock;
  refresh: Runtime["refresh"];
  label: string;
}) {
  const [confirm, setConfirm] = useState(false);
  const canChange = attachmentPermissions(item, props, workspace, attached);
  return (
    <>
      <ToggleSwitch
        aria-label={label}
        checked={attached}
        disabled={locked || !canChange || machineLock.pending || confirm}
        onChange={() => {
          if (machineLock.pending) return;
          if (attached) setConfirm(true);
          else
            void machineLock.run(async () => {
              await changeAttachment(props, workspace, item, true);
              await refresh();
            });
        }}
      />
      {confirm && canChange && (
        <DetachConfirmation
          workspace={workspace}
          item={item}
          close={() => setConfirm(false)}
          perform={() =>
            machineLock.run(async () => {
              await changeAttachment(props, workspace, item, false);
              await refresh();
            }, true)
          }
        />
      )}
    </>
  );
}

function MachineWorkspaces({
  props,
  runtime,
  item,
  machineLock,
}: {
  props: FleetProps;
  runtime: Runtime;
  item: Machine;
  machineLock: MachineLock;
}) {
  const { t } = useLocale();
  const { authority, refresh, scope } = runtime;
  const spaces = props.org.workspaces.filter(
    (space) =>
      space.lifecycle !== "deleted" &&
      (item.cloud || workspaceCapabilities(props.org, space).workspaceWrite),
  );
  if ((!item.cloud && (!item.own || spaces.length < 2)) || !spaces.length)
    return null;
  return (
    <SettingsCard title={t("org.workspaces")}>
      {item.cloud && props.org.workspaces.length > 1 && (
        <div className="machine-scope-setting stack">
          <SegmentedControl
            label={t("runtime.workspaceScope")}
            value={item.cloud.workspace_scope}
            disabled={!authority.organizationWrite || machineLock.pending}
            onChange={(workspace_scope) =>
              void machineLock.run(async () => {
                const updated = required(
                  await api.PATCH(`${cloudOrg}/connections/{machine_id}`, {
                    params: { path: { org: scope.org, machine_id: item.id } },
                    body: { workspace_scope },
                  }),
                );
                updateCloudConnection(scope.org, updated);
                await refresh();
              })
            }
            options={[
              {
                value: "all_workspaces",
                label: t("runtime.allWorkspacesAuto"),
              },
              {
                value: "selected_workspaces",
                label: t("runtime.selectedWorkspaces"),
              },
            ]}
          />
          <p className="muted">
            {t(
              item.shared
                ? "runtime.autoIncludeWorkspaces"
                : "runtime.selectedWorkspacesHelp",
            )}
          </p>
        </div>
      )}
      {spaces.map((space) => (
        <SettingRow
          key={space.workspace_id}
          label={space.name}
          hint={
            space.lifecycle === "archived"
              ? t("runtime.archivedWorkspace")
              : undefined
          }
        >
          <WorkspaceToggle
            props={props}
            workspace={space}
            item={item}
            attached={item.workspaceIds.includes(space.workspace_id)}
            machineLock={machineLock}
            refresh={refresh}
            label={t("runtime.machineForWorkspace", {
              machine: item.name,
              workspace: space.name,
            })}
          />
        </SettingRow>
      ))}
    </SettingsCard>
  );
}

function WorkspaceSummary({
  item,
  props,
}: {
  item: Machine;
  props: FleetProps;
}) {
  const { t } = useLocale();
  if (item.shared) {
    const total = props.org.workspaces.filter(
      (space) => space.lifecycle === "active",
    ).length;
    const active = props.org.workspaces.filter(
      (space) =>
        space.lifecycle === "active" &&
        item.workspaceIds.includes(space.workspace_id),
    ).length;
    return (
      <>
        {active < total
          ? t("runtime.allWorkspacesActive", { active, total })
          : t("runtime.allWorkspaces")}
      </>
    );
  }
  if (!item.workspaceIds.length) return <>{t("runtime.unassignedMachine")}</>;
  const names = props.org.workspaces
    .filter((space) => item.workspaceIds.includes(space.workspace_id))
    .map((space) => space.name);
  if (!names.length)
    return (
      <>
        {t("runtime.workspaceSelectionCount", {
          count: item.workspaceIds.length,
        })}
      </>
    );
  const additional = item.workspaceIds.length - Math.min(2, names.length);
  return (
    <>
      <bdi>{names.slice(0, 2).join(", ")}</bdi>
      {additional > 0 && ` +${additional}`}
    </>
  );
}

function MachineRow({
  item,
  props,
  runtime,
  view,
  detail = false,
  machineLock,
}: {
  item: Machine;
  props: FleetProps;
  runtime: Runtime;
  view: "org" | "workspace";
  detail?: boolean;
  machineLock: MachineLock;
}) {
  const { t } = useLocale();
  const { authority, scope, refresh } = runtime;
  const [edit, setEdit] = useState(false);
  const [confirm, setConfirm] = useState<"detach" | "disconnect">();
  const [tab, setTab] = useState<"overview" | "catalog" | "webhook">(
    "overview",
  );
  const canToggle =
    view === "workspace" && item.shared && authority.organizationAdmin;
  const canChange =
    runtime.attached.isSuccess &&
    attachmentPermissions(item, props, props.workspace, item.attached);
  const canEdit = !!item.cloud && authority.organizationWrite;
  const canDisconnect =
    canEdit ||
    (item.kind === "local" &&
      !!item.registration?.credential_active &&
      (item.own || authority.organizationAdmin));
  const canAdd =
    item.attached &&
    item.own &&
    authority.workspaceWrite &&
    (item.kind === "local"
      ? !!item.registration?.credential_active
      : !!item.cloud && authority.organizationWrite);
  const path = { org: scope.org, machine_id: item.id };
  const status =
    item.kind === "local"
      ? item.registration?.credential_active
        ? "runtime.enrolledMachine"
        : "cloud.revoked"
      : item.cloud?.api_key_configured === false
        ? "runtime.notConfigured"
        : item.attached
          ? "runtime.enabledMachine"
          : "runtime.notEnabledHere";
  return (
    <>
      <div className="machine-row">
        <div className="row runtime-name">
          {item.provider ? (
            <ProviderIcon kind={item.provider} />
          ) : (
            <MachineMark />
          )}
          <div className="runtime-title">
            <strong>
              {detail ? (
                <bdi>{item.name}</bdi>
              ) : (
                <Link
                  to={buildPath(props, "machines", {
                    machine: item.id,
                    ...(view === "org" ? { view: "org" } : {}),
                  })}
                >
                  <bdi>{item.name}</bdi>
                </Link>
              )}
            </strong>
            <small className="muted">
              {item.kind === "local"
                ? t("runtime.local")
                : t("runtime.cloudMachine")}
              {item.provider && (
                <>
                  {" "}
                  · <ProviderLabel kind={item.provider} />
                </>
              )}
              {view === "org" && (
                <>
                  {" "}
                  · <WorkspaceSummary item={item} props={props} />
                </>
              )}
            </small>
          </div>
        </div>
        <div className="machine-row-state">
          {item.shared && <Pill>{t("runtime.orgSharedBadge")}</Pill>}
          <Pill
            tone={
              status === "cloud.revoked" || status === "runtime.notConfigured"
                ? "warning"
                : "neutral"
            }
          >
            {t(status)}
          </Pill>
        </div>
        <div className="machine-row-actions">
          {canToggle && (
            <WorkspaceToggle
              props={props}
              item={item}
              workspace={props.workspace}
              attached={item.attached}
              locked={!runtime.attached.isSuccess}
              machineLock={machineLock}
              refresh={refresh}
              label={t("runtime.machineForWorkspace", {
                machine: item.name,
                workspace: props.workspace.name,
              })}
            />
          )}
          {!canToggle &&
            view === "workspace" &&
            canChange &&
            !item.attached && (
              <Button
                size="sm"
                pending={machineLock.pending}
                onClick={() =>
                  void machineLock.run(async () => {
                    await changeAttachment(props, props.workspace, item, true);
                    await refresh();
                  })
                }
              >
                {t("runtime.attachMachine")}
              </Button>
            )}
          {canAdd && (
            <Link
              className="button button--secondary button--sm"
              to={buildPath(props, "agents", { machine: item.id, add: "1" })}
            >
              {t("runtime.addAgent")}
            </Link>
          )}
          {(canEdit ||
            canDisconnect ||
            (canChange && item.attached && !canToggle)) && (
            <ActionMenu
              label={t("runtime.connectionActions", { name: item.name })}
            >
              {canEdit && (
                <Button
                  variant="quiet"
                  disabled={machineLock.pending}
                  onClick={() => setEdit(true)}
                >
                  {t("cloud.edit")}
                </Button>
              )}
              {canChange && item.attached && !canToggle && (
                <Button
                  variant="quiet"
                  disabled={machineLock.pending}
                  onClick={() => setConfirm("detach")}
                >
                  {t("cloud.detach")}
                </Button>
              )}
              {canDisconnect && (
                <Button
                  variant="quiet-danger"
                  disabled={machineLock.pending}
                  onClick={() => setConfirm("disconnect")}
                >
                  {t(item.cloud ? "cloud.disconnect" : "cloud.revoke")}
                </Button>
              )}
            </ActionMenu>
          )}
        </div>
      </div>
      <ErrorState error={machineLock.error} />
      {detail && (
        <>
          {item.cloud && (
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
            <>
              {item.kind === "local" && (
                <SettingsCard title={t("runtime.overview")}>
                  <ObservedHarnesses
                    observed={item.registration?.observed_runtime_capabilities}
                  />
                  {item.attached && (
                    <SchedulingInstructions
                      path={{ ...scope, machine: item.id }}
                      edit={item.own && authority.workspaceWrite}
                    />
                  )}
                </SettingsCard>
              )}
              {item.cloud && (
                <SettingsCard title={t("runtime.overview")}>
                  <p className="muted">
                    <bdi>{item.cloud.base_url}</bdi>
                  </p>
                </SettingsCard>
              )}
              <MachineWorkspaces
                props={props}
                runtime={runtime}
                item={item}
                machineLock={machineLock}
              />
            </>
          )}
          {item.cloud && tab === "catalog" && authority.organizationAdmin && (
            <Catalog path={path} writable={authority.organizationWrite} />
          )}
          {item.cloud && tab === "webhook" && authority.organizationAdmin && (
            <CloudWebhook
              path={path}
              writable={authority.organizationWrite}
              changed={() => void refresh()}
            />
          )}
        </>
      )}
      {item.cloud && edit && canEdit && (
        <ConnectionForm
          org={props.org}
          kind={item.cloud.provider_kind}
          connection={item.cloud}
          close={() => setEdit(false)}
          done={(connection, rotated) => {
            updateCloudConnection(scope.org, connection, rotated);
            setEdit(false);
            void machineLock.run(async () => {
              await refresh();
            });
          }}
        />
      )}
      {confirm === "detach" && canChange && item.attached && (
        <DetachConfirmation
          item={item}
          workspace={props.workspace}
          close={() => setConfirm(undefined)}
          perform={() =>
            machineLock.run(async () => {
              await changeAttachment(props, props.workspace, item, false);
              await refresh();
            }, true)
          }
        />
      )}
      {confirm === "disconnect" && canDisconnect && (
        <ConfirmAction
          title={t(
            item.cloud
              ? "connections.disconnectCloudService"
              : "fleet.revokeMachineCredential",
          )}
          label={t(item.cloud ? "cloud.disconnect" : "cloud.revoke")}
          detail={
            item.cloud
              ? t(
                  "connections.disconnectingAffectsTheEntireOrganizationAndRevokes",
                )
              : t("fleet.machineRevokeWarning", { name: item.name })
          }
          close={() => setConfirm(undefined)}
          perform={() =>
            machineLock.run(async () => {
              const result = item.cloud
                ? await api.DELETE(`${cloudOrg}/connections/{machine_id}`, {
                    params: { path },
                  })
                : await api.DELETE(
                    "/api/browser/organizations/{org}/machines/{machine}/credential",
                    { params: { path: { org: scope.org, machine: item.id } } },
                  );
              ensureOk(result.response);
              await refresh();
            }, true)
          }
        />
      )}
    </>
  );
}

export function MachinesPage(props: FleetProps) {
  const { t } = useLocale();
  const runtime = useRuntime(props);
  const {
    authority,
    scope,
    attached,
    cloud,
    registrations,
    refresh,
    isAttached,
  } = runtime;
  const [params, setParams] = useSearchParams();
  const navigate = useNavigate();
  const [adding, setAdding] = useState(false);
  const [filter, setFilter] = useState<"all" | "cloud" | "local">("all");
  const [pendingMachines, setPendingMachines] = useState<ReadonlySet<string>>(
    () => new Set(),
  );
  const pendingRef = useRef(new Set<string>());
  const [machineErrors, setMachineErrors] = useState<Record<string, unknown>>(
    {},
  );
  const runMachineMutation = useCallback(
    async (
      machineId: string,
      work: () => Promise<void>,
      rethrow = false,
    ): Promise<void> => {
      if (pendingRef.current.has(machineId)) return;
      pendingRef.current.add(machineId);
      setPendingMachines(new Set(pendingRef.current));
      setMachineErrors((current) => {
        if (!(machineId in current)) return current;
        const next = { ...current };
        delete next[machineId];
        return next;
      });
      try {
        await work();
      } catch (error) {
        if (rethrow) throw error;
        setMachineErrors((current) => ({ ...current, [machineId]: error }));
      } finally {
        pendingRef.current.delete(machineId);
        setPendingMachines(new Set(pendingRef.current));
      }
    },
    [],
  );
  const lockFor = (machineId: string): MachineLock => ({
    pending: pendingMachines.has(machineId),
    error: machineErrors[machineId],
    run: (work, rethrow = false) =>
      runMachineMutation(machineId, work, rethrow),
  });
  const canViewOrg =
    authority.organizationAdmin && props.org.workspaces.length > 1;
  const view = canViewOrg && params.get("view") === "org" ? "org" : "workspace";
  const selected = params.get("machine") ?? params.get("connection");
  const setup = params.get("setup");
  const adminCloud = cloud ? (readable(cloud) ?? []) : [];
  const attachedRows = readable(attached) ?? [];
  // W/machines returns registration summaries. W/machines/{id} has the provider
  // and scope projection that Members can read without consulting Org credentials.
  const managedWithoutMetadata = attachedRows.filter(
    (row) =>
      row.kind === "managed_service" &&
      !adminCloud.some(
        (connection) => connection.machine_id === row.machine_id,
      ),
  );
  const metadata = useQueries({
    queries: managedWithoutMetadata.map((row) =>
      machineBindingOptions({ ...scope, machine: row.machine_id }),
    ),
  });
  const locals = new Map(
    (readable(registrations) ?? [])
      .filter((row) => row.kind === "local_daemon")
      .map((row) => [
        row.machine_id,
        localMachine(row, isAttached(row.machine_id)),
      ]),
  );
  for (const row of attachedRows)
    if (row.kind === "local_daemon" && !locals.has(row.machine_id))
      locals.set(row.machine_id, localMachine(row, true));
  const clouds = new Map(
    adminCloud.map((row) => [
      row.machine_id,
      cloudMachine(row, isAttached(row.machine_id), props.account),
    ]),
  );
  managedWithoutMetadata.forEach((row, i) => {
    const query = metadata[i];
    const info = query ? readable(query) : undefined;
    clouds.set(row.machine_id, {
      id: row.machine_id,
      name: row.name,
      kind: "cloud",
      own: row.owned_by_me,
      workspaceIds: row.workspace_ids,
      attached: true,
      shared: info?.workspace_scope === "all_workspaces",
      provider: info?.provider_kind ?? null,
    });
  });
  const all = [...locals.values(), ...clouds.values()].sort((a, b) =>
    a.name.localeCompare(b.name),
  );
  const workspaceMachines = all.filter((row) => row.attached && !row.shared);
  const sharedMachines = all.filter(
    (row) => row.shared && (row.attached || authority.organizationAdmin),
  );
  const unassignedCloud =
    !canViewOrg && authority.organizationAdmin
      ? all.filter(
          (row) => row.cloud && !row.shared && row.workspaceIds.length === 0,
        )
      : [];
  const otherLocal = all.filter(
    (row) => row.kind === "local" && !row.attached && row.own,
  );
  const busy =
    attached.isPending ||
    (authority.organizationMember && registrations.isPending) ||
    !!cloud?.isPending ||
    metadata.some((result) => result.isPending);
  const detail = all.find((row) => row.id === selected);
  const canAdd = authority.machineEnroll || authority.organizationWrite;
  const list = (rows: Machine[]) => (
    <ul className="operation-list machine-list">
      {rows.map((row) => (
        <li key={row.id}>
          <MachineRow
            props={props}
            runtime={runtime}
            item={row}
            view={view}
            machineLock={lockFor(row.id)}
          />
        </li>
      ))}
    </ul>
  );
  const close = () => {
    setAdding(false);
    if (setup)
      setParams(
        (current) => {
          const next = new URLSearchParams(current);
          next.delete("setup");
          return next;
        },
        { replace: true },
      );
  };
  const path = (
    page: "machines" | "agents",
    params: Record<string, string> = {},
  ) => buildPath(props, page, params);
  function navigateToAgent(id: string) {
    navigate(path("agents", { machine: id, add: "1" }));
  }
  return (
    <div className="operations-page runtime-page machines-page">
      {params.get("return") === "agents" && (
        <Link to={path("agents", { add: "1" })}>← {t("runtime.goAgents")}</Link>
      )}
      {selected && (
        <Link
          className="runtime-back"
          to={path("machines", view === "org" ? { view: "org" } : {})}
        >
          ← {t("settings.machines")}
        </Link>
      )}
      <WorkspaceHeading
        title={detail?.name ?? t("settings.machines")}
        detail={view === "org" ? props.org.name : props.workspace.name}
      >
        {!selected && canAdd && (
          <Button variant="primary" onClick={() => setAdding(true)}>
            {t("runtime.addMachine")}
          </Button>
        )}
      </WorkspaceHeading>
      {!selected && canViewOrg && (
        <div className="machine-view-toolbar">
          <SegmentedControl
            label={t("runtime.workspaceScope")}
            value={view}
            onChange={(value) =>
              setParams(value === "org" ? { view: "org" } : {})
            }
            options={[
              { value: "workspace", label: t("runtime.thisWorkspace") },
              { value: "org", label: t("runtime.allInOrg") },
            ]}
          />
          {view === "org" && (
            <SegmentedControl
              label={t("runtime.machineType")}
              value={filter}
              onChange={setFilter}
              options={[
                { value: "all", label: t("runtime.allMachines") },
                { value: "cloud", label: t("runtime.cloudMachine") },
                { value: "local", label: t("runtime.local") },
              ]}
            />
          )}
        </div>
      )}
      <ErrorState
        error={
          attached.error ??
          registrations.error ??
          cloud?.error ??
          metadata.find((result) => result.isError)?.error
        }
        again={() => void refresh()}
      />
      {busy && <Skeleton label={t("runtime.loadingMachines")} />}
      {selected ? (
        detail && !busy ? (
          <MachineRow
            key={detail.id}
            props={props}
            runtime={runtime}
            item={detail}
            view={view}
            detail
            machineLock={lockFor(detail.id)}
          />
        ) : (
          !busy && (
            <EmptyState
              title={t("runtime.machineNotFound")}
              detail={t("runtime.noMachines")}
            />
          )
        )
      ) : (
        !busy &&
        (view === "org" ? (
          <SettingsCard title={t("runtime.allInOrg")}>
            {all.some((row) => filter === "all" || filter === row.kind) ? (
              list(all.filter((row) => filter === "all" || filter === row.kind))
            ) : (
              <p className="muted">{t("runtime.noMachines")}</p>
            )}
          </SettingsCard>
        ) : (
          <>
            <SettingsCard title={t("runtime.workspaceMachines")}>
              {workspaceMachines.length ? (
                list(workspaceMachines)
              ) : (
                <p className="muted">{t("runtime.noWorkspaceMachines")}</p>
              )}
            </SettingsCard>
            {sharedMachines.length > 0 && (
              <SettingsCard
                title={t("runtime.organizationShared")}
                detail={t("runtime.orgSharedDescription")}
              >
                {list(sharedMachines)}
              </SettingsCard>
            )}
            {unassignedCloud.length > 0 && (
              <SettingsCard title={t("runtime.unassignedCloudMachines")}>
                {list(unassignedCloud)}
              </SettingsCard>
            )}
            {otherLocal.length > 0 && (
              <SettingsCard title={t("runtime.otherLocalMachines")}>
                {list(otherLocal)}
              </SettingsCard>
            )}
          </>
        ))
      )}
      {canAdd && (adding || setup === "cloud" || setup === "local") && (
        <AddMachine
          {...props}
          initial={
            authority.organizationWrite &&
            (setup === "cloud" ||
              (setup !== "local" && view === "org" && filter === "cloud"))
              ? "cloud"
              : "local"
          }
          close={close}
          refresh={refresh}
          refreshError={attached.error ?? registrations.error}
          machinesReady={registrations.isSuccess}
          machines={all
            .filter(
              (row) =>
                row.kind === "local" &&
                row.own &&
                row.registration?.credential_active,
            )
            .map((row) => ({
              id: row.id,
              name: row.name,
              attached: row.attached,
              reported: Boolean(
                row.registration?.observed_runtime_capabilities,
              ),
              harnesses: availableHarnesses(
                row.registration?.observed_runtime_capabilities?.harnesses,
              ),
            }))}
          {...(authority.workspaceWrite && {
            addAgent: navigateToAgent,
            reviewAttachment: (id: string) => {
              setAdding(false);
              navigate(path("machines", { machine: id }));
            },
          })}
        />
      )}
    </div>
  );
}
