import { useQueries } from "@tanstack/react-query";
import { useEffect, useRef, useState } from "react";
import {
  Link,
  Navigate,
  useLocation,
  useNavigate,
  useSearchParams,
} from "react-router";
import { workspaceCapabilities } from "../api/capabilities";
import { attachMachine, cloudOrg } from "../api/cloud";
import { organizationUsageKey } from "../api/files";
import { recoverMachineCommand } from "../api/runtime-commands";
import {
  api,
  ensureOk,
  identityEpoch,
  queryClient,
  required,
  type Schema,
} from "../api/session";
import { readable } from "../api/workspace";
import { workspaceMachineOptions } from "../api/projects";
import {
  Button,
  Checkbox,
  CodeBlock,
  Dialog,
  EmptyState,
  ErrorState,
  Icon,
  Pill,
  SegmentedControl,
  SettingsCard,
  SettingRow,
  Skeleton,
  Toast,
  ToggleSwitch,
} from "../components/ui";
import { ActionMenu } from "../components/ui/ActionMenu";
import { useAction } from "../components/ui/action";
import {
  useNavigationDraft,
  useNavigationLock,
} from "../components/ui/navigation-lock";
import { ConfirmAction } from "../components/ui/Operations";
import { formatDate } from "../i18n/locale";
import { useLocale } from "../i18n/provider";
import { organizationSettingsPath, type Workspace } from "../routes";
import { useLocalNavigation } from "../shell/NavigationGuard";
import {
  buildPath,
  refreshRuntime,
  useOrganizationFleet,
  type OrganizationFleetProps,
} from "./Fleet";
import { Catalog } from "./cloud/Catalog";
import { CloudWebhook } from "./cloud/CloudWebhook";
import { ConnectionForm } from "./cloud/ConnectionForms";
import { updateCloudConnection } from "./cloud/Connections";
import { ProviderIcon, ProviderLabel } from "./cloud/providers";
import { AddMachine } from "./fleet/AddMachine";
import {
  createMachineInstructionsSessionId,
  MachineInstructionsDialog,
} from "./fleet/Agents";
import { useLocalEnrollment } from "./fleet/local-enrollment";
import { MachineMark, ObservedHarnesses } from "./fleet/Runtime";
import { MachineRuntimeAccounts } from "./fleet/MachineRuntimeAccounts";
import { isOrgAdmin, WorkspaceHeading } from "./Workspace";

type Registration = Schema<"MachineRegistration">;
type Connection = Schema<"CloudConnection">;
type Machine = {
  id: string;
  name: string;
  own: boolean;
  workspaceIds: readonly string[];
} & (
  | { kind: "local"; registration: Registration }
  | { kind: "cloud"; connection: Connection }
);

function machinePath(props: OrganizationFleetProps, params: URLSearchParams) {
  const path = organizationSettingsPath(props.tenancy, props.org, "machines");
  return params.size ? `${path}?${params}` : path;
}

function useMachineLocks() {
  const pending = useRef(new Set<string>());
  const [state, setState] = useState<
    Record<string, { pending: boolean; error?: unknown }>
  >({});
  return (id: string) => ({
    pending: state[id]?.pending ?? false,
    error: state[id]?.error,
    run: async (job: () => Promise<void>, rethrow = false) => {
      if (pending.current.has(id)) return;
      pending.current.add(id);
      setState((current) => ({ ...current, [id]: { pending: true } }));
      try {
        await job();
        setState((current) => ({ ...current, [id]: { pending: false } }));
      } catch (error) {
        setState((current) => ({
          ...current,
          [id]: { pending: false, error: rethrow ? undefined : error },
        }));
        if (rethrow) throw error;
      } finally {
        pending.current.delete(id);
      }
    },
  });
}

type MachineLock = ReturnType<ReturnType<typeof useMachineLocks>>;

function MachineIdentity({ item }: { item: Machine }) {
  const { t } = useLocale();
  return (
    <>
      {item.kind === "cloud" ? (
        <span className="machine-mark" aria-hidden="true">
          <ProviderIcon kind={item.connection.provider_kind} />
        </span>
      ) : (
        <MachineMark />
      )}
      <span className="runtime-title">
        <strong>
          <bdi>{item.name}</bdi>
        </strong>
        <small className="muted">
          {item.kind === "cloud" ? (
            <ProviderLabel kind={item.connection.provider_kind} />
          ) : (
            t("runtime.local")
          )}
        </small>
      </span>
    </>
  );
}

function MachineStatus({ item }: { item: Machine }) {
  const { t } = useLocale();
  const ready =
    item.kind === "local"
      ? item.registration.credential_active
      : item.connection.api_key_configured;
  return (
    <Pill tone={ready ? "neutral" : "warning"}>
      {t(
        item.kind === "local"
          ? ready
            ? "runtime.enrolledMachine"
            : "cloud.revoked"
          : ready
            ? "runtime.connectionConfigured"
            : "runtime.notConfigured",
      )}
    </Pill>
  );
}

type RecoveryIssue = {
  code: string;
  setupId: string;
  expiresAt: string;
};

function RetireMachineDialog({
  org,
  machine,
  attachedWorkspaces,
  admin,
  close,
  refresh,
  onRetired,
}: {
  org: OrganizationFleetProps["org"];
  machine: Extract<Machine, { kind: "local" }>;
  attachedWorkspaces: readonly Workspace[];
  admin: boolean;
  close: () => void;
  refresh: () => Promise<void>;
  onRetired: (_name: string) => void;
}) {
  const { t } = useLocale();
  const [acknowledged, setAcknowledged] = useState(false);
  const action = useAction();

  const submit = () => {
    if (!acknowledged || action.pending) return;
    const startIdentity = identityEpoch();
    const orgId = org.organization_id;
    const machineId = machine.id;
    void action.run(async () => {
      const result = await api.DELETE(
        "/api/browser/organizations/{org}/machines/{machine}",
        { params: { path: { org: orgId, machine: machineId } } },
      );
      if (result.response.status === 404) {
        if (identityEpoch() === startIdentity) await refresh();
        ensureOk(result.response);
      }
      ensureOk(result.response);
      if (identityEpoch() !== startIdentity) return;
      await queryClient.cancelQueries({
        predicate: ({ queryKey }) =>
          queryKey[0] === "organization-machines" && queryKey[1] === orgId,
      });
      if (identityEpoch() !== startIdentity) return;
      queryClient.setQueriesData<Schema<"MachineRegistration">[]>(
        {
          predicate: ({ queryKey }) =>
            (queryKey[0] === "organization-machines" ||
              queryKey[0] === "workspace-machines") &&
            queryKey[1] === orgId,
        },
        (prev) =>
          prev ? prev.filter((row) => row.machine_id !== machineId) : prev,
      );
      queryClient.removeQueries({
        queryKey: ["runtime-accounts", orgId, machineId],
      });
      close();
      onRetired(machine.name);
    });
  };

  return (
    <Dialog
      open
      title={t("fleet.retireMachineTitle")}
      close={close}
      dismissible={!action.pending}
      footer={
        <>
          <Button disabled={action.pending} onClick={close}>
            {t("common.cancel")}
          </Button>
          <Button
            variant="danger"
            disabled={!acknowledged || action.pending}
            pending={action.pending}
            onClick={submit}
          >
            {action.pending ? t("auth.saving") : t("fleet.retireMachine")}
          </Button>
        </>
      }
    >
      <form
        className="stack"
        onSubmit={(event) => {
          event.preventDefault();
          submit();
        }}
      >
        <p>
          {t("fleet.retireMachineSummary", {
            name: machine.name,
            organization: org.name,
          })}
        </p>
        <p className="muted">{t("fleet.retireMachineEffects")}</p>
        {attachedWorkspaces.length > 0 && (
          <p className="meta">
            {t("fleet.retireMachineWorkspaces", {
              workspaces: attachedWorkspaces
                .map((space) => space.name)
                .join(", "),
            })}
          </p>
        )}
        {!admin && (
          <p className="meta">{t("fleet.retireMachineHiddenWorkspaces")}</p>
        )}
        <label className="machine-retire-confirm">
          <Checkbox
            name="confirm_retire"
            checked={acknowledged}
            disabled={action.pending}
            onChange={(event) => setAcknowledged(event.currentTarget.checked)}
          />
          <span>{t("fleet.retireMachineConfirm", { name: machine.name })}</span>
        </label>
        <ErrorState error={action.error} />
      </form>
    </Dialog>
  );
}

function MachineRecoveryDialog({
  machineName,
  recovery,
  refresh,
  close,
}: {
  machineName: string;
  recovery: RecoveryIssue;
  refresh: () => Promise<void>;
  close: () => void;
}) {
  const { locale, t } = useLocale();
  const [warnClose, setWarnClose] = useState(false);
  const refreshing = useAction();
  useNavigationDraft(true, "machine", "runtime.tokenCloseWarning");

  const command = recoverMachineCommand(location.origin, recovery.code);
  const alert = warnClose ? (
    <p className="callout" role="alert">
      {t("runtime.tokenCloseWarning")}
    </p>
  ) : undefined;
  const footer = warnClose ? (
    <>
      <Button onClick={() => setWarnClose(false)}>{t("common.cancel")}</Button>
      <Button variant="danger" onClick={close}>
        {t("common.close")}
      </Button>
    </>
  ) : (
    <>
      <Button
        variant="quiet"
        disabled={refreshing.pending}
        pending={refreshing.pending}
        onClick={() => void refreshing.run(refresh)}
      >
        {t("runtime.refreshStatus")}
      </Button>
      <Button variant="primary" onClick={close}>
        {t("common.done")}
      </Button>
    </>
  );

  return (
    <Dialog
      open
      title={t("fleet.recoveryCodeTitle", { name: machineName })}
      close={() => setWarnClose(true)}
      alert={alert}
      footer={footer}
    >
      <div className="stack">
        <p className="callout">{t("secrets.copyNow")}</p>
        <p>
          {t("fleet.recoveryCodeDetail", {
            name: machineName,
            expires: formatDate(locale, recovery.expiresAt),
          })}
        </p>
        <div className="stack" aria-label={t("secrets.command")}>
          <CodeBlock code={command} language="Shell" wrap />
        </div>
        <p className="meta">{t("fleet.recoveryProfileHint")}</p>
        <p className="meta">
          {t("secrets.setupId")}: <code>{recovery.setupId}</code>
        </p>
        <p className="muted">{t("fleet.recoveryRetireNote")}</p>
        <ErrorState error={refreshing.error} />
      </div>
    </Dialog>
  );
}

function MachineDetails({
  item,
  props,
  target,
  lock,
  refresh,
  onRetired,
  attachments,
}: {
  item: Machine;
  props: OrganizationFleetProps;
  target: Workspace | undefined;
  lock: MachineLock;
  refresh: () => Promise<void>;
  onRetired: (_name: string) => void;
  attachments: ReadonlyMap<string, boolean | undefined>;
}) {
  const { t } = useLocale();
  const where = useLocation();
  const [edit, setEdit] = useState(false);
  const [disconnect, setDisconnect] = useState(false);
  const [retire, setRetire] = useState(false);
  const [recovery, setRecovery] = useState<RecoveryIssue>();
  const recoveryAction = useAction();
  const [detach, setDetach] = useState<Workspace>();
  const [instructionsSession, setInstructionsSession] = useState<{
    sessionId: number;
    workspace: Workspace;
  }>();
  const [tab, setTab] = useState<"overview" | "catalog" | "webhook">(
    "overview",
  );
  const { org } = props;
  const admin = isOrgAdmin(org);
  const writable = admin && !org.suspended;
  const cloud = item.kind === "cloud" ? item.connection : undefined;
  const connected =
    item.kind === "cloud"
      ? !!item.connection.api_key_configured
      : item.registration.credential_active;
  const isMemberOrAdmin = org.role !== "viewer";
  const canDisconnect = cloud
    ? writable
    : connected && isMemberOrAdmin && (item.own || admin);
  const canRetire =
    item.kind === "local" && isMemberOrAdmin && (item.own || admin);
  const canRecover =
    item.kind === "local" &&
    !connected &&
    item.own &&
    isMemberOrAdmin &&
    !org.suspended;
  useNavigationLock(recoveryAction.pending && canRecover);
  const scopeKeyRef = useRef(`${org.organization_id}:${item.id}`);
  scopeKeyRef.current = `${org.organization_id}:${item.id}`;
  useEffect(() => {
    if (!canRecover) setRecovery(undefined);
  }, [canRecover]);
  useEffect(() => {
    if (!canRetire) setRetire(false);
  }, [canRetire]);
  useEffect(() => {
    if (!canDisconnect) setDisconnect(false);
  }, [canDisconnect]);
  const path = { org: org.organization_id, machine_id: item.id };
  const workspaces = org.workspaces.filter(
    (space) => space.lifecycle !== "deleted",
  );
  const attachedWorkspaces = workspaces.filter(
    (space) => attachments.get(space.workspace_id) === true,
  );
  const spaces = target
    ? [
        target,
        ...workspaces.filter(
          (space) => space.workspace_id !== target.workspace_id,
        ),
      ]
    : workspaces;
  const loginWorkspace = spaces.find((space) => {
    const access = workspaceCapabilities(org, space);
    return (
      attachments.get(space.workspace_id) === true &&
      access.organizationMember &&
      access.workspaceWrite
    );
  });
  async function change(space: Workspace, attach: boolean) {
    const params = {
      path: { org: path.org, workspace: space.workspace_id, machine: item.id },
    };
    const result = attach
      ? await api.PUT(attachMachine, { params })
      : await api.DELETE(attachMachine, { params });
    ensureOk(result.response);
    await refresh();
  }
  const issueRecovery = () => {
    if (!canRecover || recoveryAction.pending) return;
    const startIdentity = identityEpoch();
    const startScope = `${org.organization_id}:${item.id}`;
    void recoveryAction.run(async () => {
      const issued = required(
        await api.POST("/api/browser/organizations/{org}/machine-enrollments", {
          params: { path: { org: org.organization_id } },
          body: {
            kind: "local_daemon",
            workspace_ids: [],
            recovery_machine_id: item.id,
          },
        }),
      );
      if (
        identityEpoch() !== startIdentity ||
        scopeKeyRef.current !== startScope
      )
        return;
      setRecovery({
        code: issued.code,
        setupId: issued.setup_id,
        expiresAt: issued.expires_at,
      });
    });
  };
  return (
    <>
      <div className="row operation-wrap machine-detail-tools">
        <MachineStatus item={item} />
        {cloud && cloud.workspace_scope === "all_workspaces" && (
          <Pill>{t("runtime.allWorkspaces")}</Pill>
        )}
        {((cloud && writable) || canDisconnect || canRetire) && (
          <ActionMenu
            label={t("runtime.connectionActions", { name: item.name })}
          >
            {cloud && writable && (
              <Button
                variant="quiet"
                disabled={lock.pending}
                onClick={() => setEdit(true)}
              >
                {t("cloud.edit")}
              </Button>
            )}
            {canDisconnect && (
              <Button
                variant={cloud ? "quiet-danger" : "quiet"}
                disabled={lock.pending}
                onClick={() => setDisconnect(true)}
              >
                {t(cloud ? "cloud.disconnect" : "cloud.revoke")}
              </Button>
            )}
            {canRetire && (
              <Button
                variant="quiet-danger"
                disabled={lock.pending}
                onClick={() => setRetire(true)}
              >
                {t("fleet.retireMachine")}
              </Button>
            )}
          </ActionMenu>
        )}
      </div>
      {item.kind === "local" && !connected && (
        <div className="callout row spread operation-wrap">
          <span>
            {t(
              canRecover
                ? "fleet.revokedRecoverOwnerHint"
                : item.own && isMemberOrAdmin && org.suspended
                  ? "fleet.revokedRecoverSuspendedHint"
                  : "fleet.revokedRecoverAdminHint",
            )}
          </span>
          {canRecover && (
            <Button
              size="sm"
              variant="secondary"
              disabled={lock.pending || recoveryAction.pending}
              pending={recoveryAction.pending}
              onClick={issueRecovery}
            >
              {t("fleet.issueRecoveryCode")}
            </Button>
          )}
        </div>
      )}
      <ErrorState error={lock.error ?? recoveryAction.error} />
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
        <>
          {item.kind === "local" && item.own && (
            <MachineRuntimeAccounts
              path={{ org: org.organization_id, machine: item.id }}
              account={props.account}
              connected={connected}
              {...(loginWorkspace
                ? {
                    loginScope: {
                      org: org.organization_id,
                      workspace: loginWorkspace.workspace_id,
                      machine: item.id,
                    },
                  }
                : {})}
            />
          )}
          {item.kind === "local" ? (
            <SettingsCard title={t("runtime.detectedRuntimes")}>
              <ObservedHarnesses
                embedded
                observed={item.registration.observed_runtime_capabilities}
              />
            </SettingsCard>
          ) : (
            <SettingsCard title={t("runtime.overview")}>
              <p className="muted">
                <bdi>{item.connection.base_url}</bdi>
              </p>
            </SettingsCard>
          )}
          <SettingsCard kind="collection" title={t("org.workspaces")}>
            {cloud && (
              <div className="machine-scope-setting">
                <SettingRow
                  label={t("runtime.allWorkspaces")}
                  hint={t("runtime.allWorkspacesCheckboxHint")}
                >
                  <Checkbox
                    checked={cloud.workspace_scope === "all_workspaces"}
                    disabled={!writable || lock.pending}
                    aria-label={t("runtime.allWorkspaces")}
                    onChange={(event) => {
                      const workspace_scope = event.currentTarget.checked
                        ? "all_workspaces"
                        : "selected_workspaces";
                      void lock.run(async () => {
                        const updated = required(
                          await api.PATCH(
                            `${cloudOrg}/connections/{machine_id}`,
                            { params: { path }, body: { workspace_scope } },
                          ),
                        );
                        updateCloudConnection(path.org, updated);
                        await refresh();
                      });
                    }}
                  />
                </SettingRow>
              </div>
            )}
            {(["active", "archived"] as const).map((lifecycleGroup) => {
              const groupSpaces = spaces.filter((space) =>
                lifecycleGroup === "active"
                  ? space.lifecycle === "active"
                  : space.lifecycle !== "active",
              );
              if (!groupSpaces.length) return null;
              const showGroupLabel = spaces.some(
                (space) => space.lifecycle !== "active",
              );
              return (
                <div key={lifecycleGroup} className="machine-workspace-group">
                  {showGroupLabel && (
                    <div className="machine-workspace-group-label">
                      {t(
                        lifecycleGroup === "active"
                          ? "runtime.activeWorkspacesGroup"
                          : "runtime.archivedWorkspacesGroup",
                      )}
                    </div>
                  )}
                  {groupSpaces.map((space) => {
                    const authority = workspaceCapabilities(org, space);
                    const attached = attachments.get(space.workspace_id);
                    const mayRead = authority.workspaceMember || admin;
                    const mayChange =
                      attached === true
                        ? (item.own || admin) && mayRead
                        : attached === false &&
                          item.own &&
                          connected &&
                          authority.workspaceWrite;
                    const mayAdd =
                      attached &&
                      item.own &&
                      authority.workspaceWrite &&
                      connected &&
                      (!cloud || writable);
                    const mayEditInstructions =
                      attached === true &&
                      (item.own || admin) &&
                      authority.workspaceWrite;
                    return (
                      <SettingRow
                        key={space.workspace_id}
                        label={space.name}
                        hint={
                          space === target
                            ? t("runtime.targetWorkspace")
                            : space.lifecycle === "archived"
                              ? t("runtime.archivedWorkspace")
                              : undefined
                        }
                      >
                        <div className="row operation-wrap">
                          {mayEditInstructions && (
                            <Button
                              variant="quiet"
                              size="sm"
                              onClick={() =>
                                setInstructionsSession({
                                  sessionId:
                                    createMachineInstructionsSessionId(),
                                  workspace: space,
                                })
                              }
                            >
                              {t("fleet.machineInstructions")}
                            </Button>
                          )}
                          {attached && mayRead && (
                            <Link
                              state={where.state}
                              className="button button--quiet button--sm"
                              to={buildPath(
                                { ...props, workspace: space },
                                "agents",
                                { machine: item.id },
                              )}
                            >
                              {t("runtime.goAgents")}
                            </Link>
                          )}
                          {mayAdd && (
                            <Link
                              state={where.state}
                              className="button button--secondary button--sm"
                              to={buildPath(
                                { ...props, workspace: space },
                                "agents",
                                { machine: item.id, add: "1" },
                              )}
                            >
                              {t("runtime.addAgent")}
                            </Link>
                          )}
                          {attached === undefined ? (
                            <small className="muted">
                              {t("runtime.attachmentUnknown")}
                            </small>
                          ) : (
                            <ToggleSwitch
                              checked={attached}
                              disabled={!mayChange || lock.pending || !!detach}
                              aria-label={t("runtime.machineForWorkspace", {
                                machine: item.name,
                                workspace: space.name,
                              })}
                              onChange={() =>
                                attached
                                  ? setDetach(space)
                                  : void lock.run(() => change(space, true))
                              }
                            />
                          )}
                        </div>
                      </SettingRow>
                    );
                  })}
                </div>
              );
            })}
            {!spaces.length && (
              <div className="setting-row">
                <p className="muted">{t("runtime.unassignedMachine")}</p>
              </div>
            )}
          </SettingsCard>
          {instructionsSession && (
            <MachineInstructionsDialog
              key={instructionsSession.sessionId}
              editSessionId={instructionsSession.sessionId}
              title={`${t("fleet.machineInstructions")} · ${instructionsSession.workspace.name}`}
              path={{
                org: org.organization_id,
                workspace: instructionsSession.workspace.workspace_id,
                machine: item.id,
              }}
              rows={6}
              closeSession={(sessionId) =>
                setInstructionsSession((current) =>
                  current?.sessionId === sessionId ? undefined : current,
                )
              }
            />
          )}
        </>
      )}
      {cloud && tab === "catalog" && admin && (
        <Catalog path={path} writable={writable} />
      )}
      {cloud && tab === "webhook" && admin && (
        <CloudWebhook
          path={path}
          writable={writable}
          changed={() => void refresh()}
        />
      )}
      {cloud && edit && writable && (
        <ConnectionForm
          org={org}
          kind={cloud.provider_kind}
          connection={cloud}
          close={() => setEdit(false)}
          done={(connection, rotated) => {
            updateCloudConnection(path.org, connection, rotated);
            setEdit(false);
            void lock.run(refresh);
          }}
        />
      )}
      {detach && (
        <ConfirmAction
          title={t("connections.detachFromThisWorkspace")}
          label={t("cloud.detach")}
          detail={t("fleet.machineDetachWarning", {
            name: item.name,
            workspace: detach.name,
          })}
          close={() => setDetach(undefined)}
          perform={() => lock.run(() => change(detach, false), true)}
        />
      )}
      {disconnect && canDisconnect && (
        <ConfirmAction
          title={t(
            cloud
              ? "connections.disconnectCloudService"
              : "fleet.revokeMachineCredential",
          )}
          label={t(cloud ? "cloud.disconnect" : "cloud.revoke")}
          detail={
            cloud
              ? t(
                  "connections.disconnectingAffectsTheEntireOrganizationAndRevokes",
                )
              : t("fleet.machineRevokeWarning", { name: item.name })
          }
          close={() => setDisconnect(false)}
          perform={() =>
            lock.run(async () => {
              const result = cloud
                ? await api.DELETE(`${cloudOrg}/connections/{machine_id}`, {
                    params: { path },
                  })
                : await api.DELETE(
                    "/api/browser/organizations/{org}/machines/{machine}/credential",
                    { params: { path: { org: path.org, machine: item.id } } },
                  );
              ensureOk(result.response);
              await refresh();
            }, true)
          }
        />
      )}
      {retire && canRetire && item.kind === "local" && (
        <RetireMachineDialog
          org={org}
          machine={item}
          attachedWorkspaces={attachedWorkspaces}
          admin={admin}
          close={() => setRetire(false)}
          refresh={refresh}
          onRetired={(name) => {
            setRecovery(undefined);
            onRetired(name);
          }}
        />
      )}
      {recovery && canRecover && (
        <MachineRecoveryDialog
          machineName={item.name}
          recovery={recovery}
          refresh={refresh}
          close={() => setRecovery(undefined)}
        />
      )}
    </>
  );
}

export function MachinesPage(props: OrganizationFleetProps) {
  const { org } = props;
  const { t } = useLocale();
  const where = useLocation();
  const navigate = useNavigate();
  const [params, setParams] = useSearchParams();
  const [opening, setOpening] = useState<"local" | "cloud">();
  const [kindFilter, setKindFilter] = useState<"all" | "local" | "cloud">(
    "all",
  );
  const [toast, setToast] = useState("");
  const [retiredNotice, setRetiredNotice] = useState<{
    orgId: string;
    name: string;
  }>();
  const prevOrgRef = useRef(org.organization_id);
  useEffect(() => {
    if (prevOrgRef.current === org.organization_id) return;
    prevOrgRef.current = org.organization_id;
    setToast("");
    setRetiredNotice(undefined);
  }, [org.organization_id]);
  const lockFor = useMachineLocks();
  const admin = isOrgAdmin(org);
  const canEnroll = org.role !== "viewer" && !org.suspended;
  const canConnect = admin && !org.suspended;
  const selected = params.get("machine");
  const target = org.workspaces.find(
    (space) =>
      space.workspace_id === params.get("workspace") &&
      space.lifecycle !== "deleted",
  );
  const targetWrite =
    target && workspaceCapabilities(org, target).workspaceWrite
      ? target
      : undefined;
  const returnToAgents =
    target &&
    params.get("return") === "agents" &&
    (target.effective_role !== "viewer" || admin);
  const requested = opening ?? params.get("setup");
  const setup =
    requested === "cloud" && canConnect
      ? "cloud"
      : requested === "local" && canEnroll
        ? "local"
        : undefined;
  const { registrations, cloud, refresh } = useOrganizationFleet(props, true);
  const enrollment = useLocalEnrollment(props.account, org.organization_id);
  // The URL seeds the picker; the issued scope controls enrollment follow-up.
  const issuedWorkspace = enrollment.issue?.setupId
    ? enrollment.issue.workspace
    : undefined;
  const enrollmentWorkspace = issuedWorkspace
    ? org.workspaces.find(
        (space) =>
          space.workspace_id === issuedWorkspace &&
          workspaceCapabilities(org, space).workspaceWrite,
      )
    : undefined;
  const canAttachAnyWorkspace =
    !org.suspended &&
    org.workspaces.some(
      (space) =>
        space.lifecycle !== "deleted" &&
        workspaceCapabilities(org, space).workspaceWrite,
    );
  const locals: Machine[] = (readable(registrations) ?? [])
    .filter((item) => item.kind === "local_daemon")
    .map((registration) => ({
      kind: "local",
      registration,
      id: registration.machine_id,
      name: registration.name,
      own: registration.owned_by_me,
      workspaceIds: registration.workspace_ids,
    }));
  const connections: Machine[] = (cloud ? (readable(cloud) ?? []) : []).map(
    (connection) => ({
      kind: "cloud",
      connection,
      id: connection.machine_id,
      name: connection.name,
      own: connection.owner_account_id === props.account,
      workspaceIds: connection.workspace_ids,
    }),
  );
  const item = [...locals, ...connections].find(({ id }) => id === selected);
  // Org summaries for regular members omit bindings outside explicit membership.
  // A verified target projection supplies the attachment state instead of guessing from an absent ID.
  const spaces = org.workspaces.filter(
    (space) =>
      space.lifecycle !== "deleted" &&
      (space.effective_role !== "viewer" || admin) &&
      ((!admin && (item || space === enrollmentWorkspace)) ||
        (space === target && (!admin || !item))),
  );
  const projections = useQueries({
    queries: spaces.map((space) =>
      workspaceMachineOptions({
        org: org.organization_id,
        workspace: space.workspace_id,
      }),
    ),
  });
  const observed = (workspace: Workspace, id: string, nonOwner = false) => {
    const result =
      projections[
        spaces.findIndex(
          (space) => space.workspace_id === workspace.workspace_id,
        )
      ];
    const rows = result ? readable(result) : undefined;
    return rows?.some(
      (row) => row.machine_id === id && (!nonOwner || !row.owned_by_me),
    );
  };
  const isAttached = (machine: Machine, workspace: Workspace) =>
    machine.workspaceIds.includes(workspace.workspace_id) ||
    (admin ? false : observed(workspace, machine.id));
  const busy = registrations.isPending || !!cloud?.isPending;
  const context = new URLSearchParams();
  if (target) context.set("workspace", target.workspace_id);
  if (returnToAgents) context.set("return", "agents");
  const contextSearch = context.toString();
  const nav = useLocalNavigation();
  const navLocked = nav?.locked ?? false;
  const refreshRef = useRef(refresh);
  refreshRef.current = refresh;
  useEffect(() => {
    if (
      !retiredNotice ||
      retiredNotice.orgId !== org.organization_id ||
      navLocked
    )
      return;
    setRetiredNotice(undefined);
    const nextParams = new URLSearchParams(contextSearch);
    void navigate(machinePath(props, nextParams), {
      replace: true,
      state: where.state,
    });
    setToast(t("fleet.machineRetiredToast", { name: retiredNotice.name }));
    void Promise.all([
      refreshRef.current(),
      queryClient.invalidateQueries({
        queryKey: organizationUsageKey(org.organization_id),
      }),
      queryClient.invalidateQueries({
        predicate: ({ queryKey }) =>
          queryKey[0] === "workspace" &&
          queryKey[1] === org.organization_id &&
          (queryKey[3] === "roster" || queryKey[3] === "project"),
      }),
    ]);
  }, [
    retiredNotice,
    navLocked,
    org,
    props,
    contextSearch,
    navigate,
    where.state,
    t,
  ]);
  if (
    selected &&
    !item &&
    !busy &&
    target &&
    observed(target, selected, true) === true
  ) {
    return (
      <Navigate
        replace
        to={buildPath({ ...props, workspace: target }, "agents", {
          machine: selected,
        })}
        state={where.state}
      />
    );
  }
  const enrollmentMachines = locals.flatMap((row) =>
    row.kind === "local" && row.own
      ? [
          {
            id: row.id,
            name: row.name,
            attached:
              !!enrollmentWorkspace &&
              isAttached(row, enrollmentWorkspace) === true,
            credentialActive: row.registration.credential_active,
            reported: !!row.registration.observed_runtime_capabilities,
            runtimes: (
              row.registration.observed_runtime_capabilities?.harnesses ?? []
            ).map((entry) => ({
              harness: entry.harness,
              version: entry.version ?? null,
              availableChannels: entry.available_channels,
            })),
          },
        ]
      : [],
  );
  const close = () => {
    enrollment.reset();
    setOpening(undefined);
    if (params.has("setup"))
      setParams(
        (prior) => {
          const next = new URLSearchParams(prior);
          next.delete("setup");
          return next;
        },
        { replace: true, state: where.state },
      );
  };
  const list = (rows: Machine[]) => (
    <ul className="operation-list machine-list collection-list">
      {rows.map((row) => {
        const search = new URLSearchParams(context);
        search.set("machine", row.id);
        const attached = org.workspaces
          .filter((space) => row.workspaceIds.includes(space.workspace_id))
          .map(({ name }) => name);
        return (
          <li key={row.id} className="machine-row">
            <Link
              className="row runtime-name"
              to={machinePath(props, search)}
              state={where.state}
            >
              <MachineIdentity item={row} />
            </Link>
            <span className="muted machine-workspace-summary">
              {attached.length
                ? attached.join(", ")
                : admin
                  ? t("runtime.unassignedMachine")
                  : ""}
            </span>
            <div className="row machine-row-status">
              <MachineStatus item={row} />
              {row.kind === "cloud" &&
                row.connection.workspace_scope === "all_workspaces" && (
                  <Pill>{t("runtime.allWorkspaces")}</Pill>
                )}
            </div>
          </li>
        );
      })}
    </ul>
  );
  const startLocalEnrollment = () => {
    setOpening("local");
    enrollment.start(targetWrite?.workspace_id ?? "");
  };
  const allMachines = [...locals, ...connections];
  const visibleMachines =
    kindFilter === "local"
      ? locals
      : kindFilter === "cloud"
        ? connections
        : allMachines;
  const directoryEmpty =
    !busy && !registrations.error && !cloud?.error && allMachines.length === 0;
  return (
    <div
      className={`operations-page runtime-page machines-page${selected ? " machine-detail" : ""}`}
    >
      <WorkspaceHeading title={item?.name ?? t("settings.machines")}>
        {!selected && (
          <div className="row operation-wrap">
            {returnToAgents && target && (
              <Link
                className="button button--quiet button--sm"
                to={buildPath({ ...props, workspace: target }, "agents")}
                state={where.state}
              >
                <Icon name="bot" />
                {t("runtime.returnToWorkspaceAgents")}
              </Link>
            )}
            {allMachines.length > 0 && canConnect && (
              <Button
                variant="secondary"
                icon={<Icon name="cloud" />}
                onClick={() => setOpening("cloud")}
              >
                {t("runtime.connectService")}
              </Button>
            )}
            {allMachines.length > 0 && canEnroll && (
              <Button
                variant="primary"
                icon={<Icon name="plus" />}
                onClick={startLocalEnrollment}
              >
                {t("runtime.enrollMachineTitle")}
              </Button>
            )}
          </div>
        )}
      </WorkspaceHeading>
      {selected && (
        <>
          <Link
            className="button button--quiet button--sm machine-detail-back"
            to={machinePath(props, context)}
            state={where.state}
          >
            <Icon name="back" />
            {t("settings.machines")}
          </Link>
          <ErrorState
            error={
              registrations.error ??
              cloud?.error ??
              projections.find((result) => result.isError)?.error
            }
            again={() => void refresh()}
          />
        </>
      )}
      {selected ? (
        item ? (
          <MachineDetails
            key={`${org.organization_id}:${item.id}`}
            item={item}
            props={props}
            target={target}
            lock={lockFor(item.id)}
            refresh={refresh}
            onRetired={(name) => {
              setRetiredNotice({ orgId: org.organization_id, name });
            }}
            attachments={
              new Map(
                org.workspaces.map((space) => [
                  space.workspace_id,
                  isAttached(item, space),
                ]),
              )
            }
          />
        ) : busy || projections.some((result) => result.isPending) ? (
          <Skeleton label={t("runtime.loadingMachines")} />
        ) : (
          !registrations.error &&
          !cloud?.error && (
            <EmptyState variant="page" title={t("runtime.machineNotFound")} />
          )
        )
      ) : (
        <div className="machine-flat-directory stack">
          <ErrorState
            error={registrations.error ?? cloud?.error}
            again={() => void refresh()}
          />
          {allMachines.length > 0 && cloud !== undefined && (
            <div className="machine-view-toolbar">
              <SegmentedControl
                label={t("runtime.machineType")}
                value={kindFilter}
                onChange={setKindFilter}
                options={[
                  {
                    value: "all",
                    label: t("runtime.filterAllDevices", {
                      count: allMachines.length,
                    }),
                  },
                  {
                    value: "local",
                    label: t("runtime.filterLocalDevices", {
                      count: locals.length,
                    }),
                  },
                  {
                    value: "cloud",
                    label: t("runtime.filterCloudRuntimes", {
                      count: connections.length,
                    }),
                  },
                ]}
              />
            </div>
          )}
          {busy && !allMachines.length ? (
            <Skeleton label={t("runtime.loadingMachines")} />
          ) : directoryEmpty ? (
            <EmptyState
              icon="monitor"
              title={t("runtime.emptyDevicesTitle")}
              detail={t("runtime.emptyDevicesDetail")}
            >
              {canEnroll && (
                <Button
                  variant="primary"
                  icon={<Icon name="plus" />}
                  onClick={startLocalEnrollment}
                >
                  {t("runtime.enrollMachineTitle")}
                </Button>
              )}
              {canConnect && (
                <Button
                  variant="secondary"
                  icon={<Icon name="cloud" />}
                  onClick={() => setOpening("cloud")}
                >
                  {t("runtime.connectService")}
                </Button>
              )}
            </EmptyState>
          ) : visibleMachines.length > 0 ? (
            list(visibleMachines)
          ) : (
            <EmptyState variant="filtered" title={t("runtime.noMachines")}>
              <Button size="sm" onClick={() => setKindFilter("all")}>
                {t("runtime.clearMachineFilter")}
              </Button>
            </EmptyState>
          )}
        </div>
      )}
      {setup && (
        <AddMachine
          key={setup}
          org={org}
          workspace={targetWrite}
          initial={setup}
          close={close}
          refresh={refresh}
          refreshError={registrations.error}
          machinesReady={registrations.isSuccess}
          machines={enrollmentMachines}
          enrollment={enrollment}
          chooseWorkspace
          {...(enrollmentWorkspace
            ? {
                addAgent: (id: string) => {
                  close();
                  void refreshRuntime(
                    org.organization_id,
                    enrollmentWorkspace.workspace_id,
                  );
                  void navigate(
                    buildPath(
                      { ...props, workspace: enrollmentWorkspace },
                      "agents",
                      {
                        machine: id,
                        add: "1",
                      },
                    ),
                    { state: where.state },
                  );
                },
              }
            : {})}
          {...(enrollmentWorkspace || canAttachAnyWorkspace
            ? {
                reviewAttachment: (id: string) => {
                  close();
                  const next = new URLSearchParams({ machine: id });
                  const focusWorkspace = enrollmentWorkspace ?? targetWrite;
                  if (focusWorkspace)
                    next.set("workspace", focusWorkspace.workspace_id);
                  if (returnToAgents) next.set("return", "agents");
                  void navigate(machinePath(props, next), {
                    state: where.state,
                  });
                },
              }
            : {})}
        />
      )}
      <Toast message={toast} />
    </div>
  );
}
