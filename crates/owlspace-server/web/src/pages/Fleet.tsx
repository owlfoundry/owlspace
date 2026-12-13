import { Connections, useCloudConnections } from "./cloud/Connections";
import { workspaceCapabilities } from "../api/capabilities";
import { useLocale } from "../i18n/provider";
import { useQueries, useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { useSearchParams } from "react-router";
import { api, ensureOk, required, type Schema } from "../api/session";
import {
  ProjectPicker,
  workspaceMachineOptions,
  type ProjectScope,
} from "../components/ProjectPicker";
import {
  authorizedData,
  ConfirmAction,
  localOnly,
  SecretReveal,
  VerifiedForm,
  type AuthModes,
  type Reveal,
} from "../components/ui/Operations";
import {
  Button,
  Dialog,
  EmptyState,
  ErrorState,
  Pill,
  SettingRow,
  SettingsCard,
  Skeleton,
  ToggleSwitch,
} from "../components/ui";
import { useAction } from "../components/ui/action";
import { WorkspaceHeading, type WorkspaceProps } from "./Workspace";
import {
  MachineAgents,
  machineBindingOptions,
  SchedulingInstructions,
} from "./fleet/Agents";
import { DispatchGroups } from "./fleet/Groups";
import { MachineMark, ObservedHarnesses } from "./fleet/Runtime";

function EnrollMachine({
  scope,
  workspaceName,
  canAttach,
  modes,
  close,
}: {
  scope: ProjectScope;
  workspaceName: string;
  canAttach: boolean;
  modes: AuthModes;
  close: () => void;
}) {
  const { t } = useLocale();
  const [reveal, setReveal] = useState<Reveal | null>(null);
  const [issuing, setIssuing] = useState(false);
  if (reveal) return <SecretReveal reveal={reveal} close={close} />;
  return (
    <Dialog title={t("fleet.enroll")} open close={close} dismissible={!issuing}>
      <p>{t("fleet.enrollNote")}</p>
      <VerifiedForm
        onPendingChange={setIssuing}
        local={localOnly(modes)}
        label={t("fleet.issueToken")}
        onSubmit={async (form) => {
          const workspace_ids =
            canAttach && form.has("attach") ? [scope.workspace] : [];
          const data = authorizedData(
            await api.POST(
              "/api/browser/organizations/{org}/machine-enrollments",
              {
                params: { path: { org: scope.org } },
                body: { kind: "local_daemon", workspace_ids },
              },
            ),
          );
          setReveal({
            label: t("fleet.machineEnrollmentToken"),
            value: data.code,
            command: `owlspace enroll ${location.origin} --profile default`,
            detail: t("fleet.pasteTheTokenIntoTheHiddenPrompt"),
          });
        }}
      >
        {canAttach && (
          <SettingRow
            label={t("fleet.attachOnEnroll", { workspace: workspaceName })}
          >
            <ToggleSwitch name="attach" />
          </SettingRow>
        )}
      </VerifiedForm>
    </Dialog>
  );
}

type Machine = Schema<"MachineRegistration">;
function MachineCard({
  machine,
  scope,
  workspaceName,
  workspaces,
  attached,
  manageable,
  writable,
  modes,
  refresh,
}: {
  machine: Machine;
  scope: ProjectScope;
  workspaceName: string;
  workspaces: string[];
  attached: boolean;
  manageable: boolean;
  writable: boolean;
  modes: AuthModes;
  refresh: () => void;
}) {
  const { t } = useLocale();
  const [instructions, setInstructions] = useState(false);
  const [confirm, setConfirm] = useState<"revoke" | "detach" | null>(null);
  const action = useAction();
  const path = { ...scope, machine: machine.machine_id };
  const binding = useQuery({
    ...machineBindingOptions(path),
    enabled: attached,
  });
  return (
    <li className="panel fleet-machine">
      <header className="row spread operation-wrap fleet-machine-header">
        <div className="row machine-name">
          <MachineMark />
          <div>
            <h2>{machine.name}</h2>
            <p className="muted">
              {machine.kind === "local_daemon"
                ? t("fleet.localMachine")
                : t("fleet.managedService")}
            </p>
          </div>
        </div>
        <div className="row operation-wrap machine-status">
          <Pill tone={machine.credential_active ? "neutral" : "warning"}>
            {machine.credential_active
              ? machine.kind === "local_daemon"
                ? t("fleet.presenceUnknown")
                : t("fleet.configured")
              : t("cloud.revoked")}
          </Pill>
        </div>
      </header>
      <div className="stack fleet-machine-body">
        <div className="row spread operation-wrap">
          <div className="row operation-wrap">
            <span className="muted">{t("fleet.visibleWorkspaces")}</span>
            {workspaces.length ? (
              workspaces.map((name, index) => <Pill key={index}>{name}</Pill>)
            ) : (
              <span className="muted">{t("fleet.notAttached")}</span>
            )}
          </div>
          {manageable && (
            <div className="row operation-wrap">
              {attached ? (
                <Button onClick={() => setConfirm("detach")}>
                  {t("fleet.detach")}
                </Button>
              ) : (
                writable &&
                machine.credential_active && (
                  <Button
                    disabled={action.pending}
                    onClick={() =>
                      void action.run(async () => {
                        ensureOk(
                          (
                            await api.PUT(
                              "/api/browser/organizations/{org}/workspaces/{workspace}/machines/{machine}",
                              { params: { path } },
                            )
                          ).response,
                        );
                        refresh();
                      })
                    }
                  >
                    {action.pending
                      ? t("fleet.attaching")
                      : t("fleet.attachToWorkspace")}
                  </Button>
                )
              )}
              {machine.credential_active && (
                <Button
                  variant="quiet-danger"
                  onClick={() => setConfirm("revoke")}
                >
                  {t("fleet.revoke")}
                </Button>
              )}
            </div>
          )}
        </div>
        <ErrorState error={action.error} />
        <ObservedHarnesses observed={machine.observed_runtime_capabilities} />
        {attached && (
          <>
            {binding.isPending && <Skeleton label={t("fleet.loadingAgents")} />}
            <ErrorState
              error={binding.error}
              again={() => void binding.refetch()}
            />
            {binding.data && (
              <MachineAgents
                path={path}
                machine={machine}
                binding={binding.data}
                edit={manageable && writable}
                modes={modes}
                refresh={binding.refetch}
              />
            )}
            <div className="machine-instructions">
              <Button
                variant="quiet"
                aria-expanded={instructions}
                onClick={() => setInstructions(!instructions)}
              >
                {instructions
                  ? t("fleet.hideMachineInstructions")
                  : t("fleet.machineInstructions")}
              </Button>
            </div>
            {instructions && (
              <SchedulingInstructions
                path={path}
                edit={manageable && writable}
              />
            )}
          </>
        )}
      </div>
      {confirm && (
        <ConfirmAction
          title={
            confirm === "revoke"
              ? t("fleet.revokeMachineCredential")
              : t("fleet.detachMachine")
          }
          label={confirm === "revoke" ? t("cloud.revoke") : t("fleet.detach")}
          detail={
            confirm === "revoke"
              ? t("fleet.machineRevokeWarning", { name: machine.name })
              : t("fleet.machineDetachWarning", {
                  name: machine.name,
                  workspace: workspaceName,
                })
          }
          close={() => setConfirm(null)}
          perform={async () => {
            ensureOk(
              (confirm === "revoke"
                ? await api.DELETE(
                    "/api/browser/organizations/{org}/machines/{machine}/credential",
                    {
                      params: {
                        path: { org: path.org, machine: path.machine },
                      },
                    },
                  )
                : await api.DELETE(
                    "/api/browser/organizations/{org}/workspaces/{workspace}/machines/{machine}",
                    { params: { path } },
                  )
              ).response,
            );
            if (confirm === "detach") setInstructions(false);
            refresh();
          }}
        />
      )}
    </li>
  );
}

export function Fleet({
  org,
  workspace,
  tenancy,
  capabilities,
  personal = false,
  account,
}: WorkspaceProps & {
  capabilities: AuthModes;
  personal?: boolean;
  account: string;
}) {
  const { t } = useLocale();
  const auth = workspaceCapabilities(org, workspace);
  const cloud = useCloudConnections(
    org.organization_id,
    !personal && auth.organizationAdmin,
  );
  const knownCloud = new Set(
    (!personal && auth.organizationAdmin ? cloud.data : undefined)?.map(
      (conn) => conn.machine_id,
    ),
  );
  const [search, setSearch] = useSearchParams();
  const [enroll, setEnroll] = useState(false);
  const [connectOpen, setConnectOpen] = useState(false);
  const scope = { org: org.organization_id, workspace: workspace.workspace_id };
  const writable = auth.workspaceWrite;
  const canEnroll = auth.machineEnroll;
  const canManage = auth.workspaceAdmin && !personal;
  const openSetup = canEnroll && (enroll || search.get("setup") === "1");
  const orgMachines = useQuery({
    queryKey: ["organization-machines", scope.org],
    enabled: auth.organizationMember,
    queryFn: async ({ signal }) =>
      required(
        await api.GET("/api/browser/organizations/{org}/machines", {
          params: { path: { org: scope.org } },
          signal,
        }),
      ),
  });
  const attached = useQuery({
    ...workspaceMachineOptions(scope),
    enabled: !personal || auth.workspaceMember,
  });
  const otherWorkspaces = org.workspaces.filter(
    (candidate) => candidate.workspace_id !== scope.workspace,
  );
  const otherBindings = useQueries({
    queries: (personal ? [] : otherWorkspaces).map((candidate) =>
      workspaceMachineOptions({
        org: scope.org,
        workspace: candidate.workspace_id,
      }),
    ),
  });
  const refresh = () => {
    if (org.role !== "viewer") void orgMachines.refetch();
    void attached.refetch();
  };
  const manageableIds = new Set(
    orgMachines.data?.map((machine) => machine.machine_id),
  );
  const attachedIds = new Set(
    attached.data?.map((machine) => machine.machine_id),
  );
  const machines = (
    personal
      ? (orgMachines.data ?? [])
      : [
          ...(attached.data ?? []),
          ...(orgMachines.data ?? []).filter(
            (machine) => !attachedIds.has(machine.machine_id),
          ),
        ]
  ).filter((machine) =>
    personal
      ? machine.kind === "local_daemon"
      : !knownCloud.has(machine.machine_id),
  );
  const pending =
    (!personal && attached.isPending) ||
    (auth.organizationMember && orgMachines.isPending);
  const errors =
    attached.error ??
    orgMachines.error ??
    otherBindings.find((binding) => binding.isError)?.error;
  return (
    <div className="operations-page">
      <WorkspaceHeading
        title={t(personal ? "settings.machines" : "settings.agents")}
      >
        {!personal && auth.organizationWrite ? (
          <Button variant="primary" onClick={() => setConnectOpen(true)}>
            {t("cloud.connect")}
          </Button>
        ) : (
          canEnroll && (
            <Button variant="primary" onClick={() => setEnroll(true)}>
              {t("fleet.enroll")}
            </Button>
          )
        )}
      </WorkspaceHeading>
      <section className="operation-section" aria-label={t("fleet.machines")}>
        <header className="row spread operation-wrap operation-section-head">
          <div>
            <h2>
              {machines.some((machine) => machine.kind !== "local_daemon")
                ? t("fleet.machines")
                : t("fleet.localMachines")}
            </h2>
            <p className="muted">
              {org.name} / {workspace.name}
            </p>
          </div>
          {!pending && (
            <Pill>{t("fleet.countVisible", { count: machines.length })}</Pill>
          )}
        </header>
        <ErrorState
          error={errors}
          again={() => {
            refresh();
            otherBindings.forEach((binding) => void binding.refetch());
          }}
        />
        {pending && <Skeleton label={t("fleet.loadingMachines")} />}
        {!pending && !errors && machines.length === 0 && (
          <EmptyState
            title={t("fleet.noMachines")}
            detail={
              canEnroll
                ? t("fleet.enrollAMachineFromYourTerminalThen")
                : t("fleet.machinesAttachedToThisWorkspaceAppearHere")
            }
          />
        )}
        {machines.length > 0 && (
          <ul className="operation-list">
            {machines.map((machine) => {
              const binding = attachedIds.has(machine.machine_id);
              const labels = binding ? [workspace.name] : [];
              otherBindings.forEach((result, index) => {
                const name = otherWorkspaces[index]?.name;
                if (
                  name &&
                  result.data?.some(
                    (entry) => entry.machine_id === machine.machine_id,
                  )
                )
                  labels.push(name);
              });
              return (
                <MachineCard
                  key={machine.machine_id}
                  machine={machine}
                  scope={scope}
                  workspaceName={workspace.name}
                  workspaces={labels}
                  attached={binding}
                  manageable={manageableIds.has(machine.machine_id)}
                  writable={writable}
                  modes={capabilities}
                  refresh={refresh}
                />
              );
            })}
          </ul>
        )}
      </section>
      <SettingsCard
        title={t("fleet.projects")}
        detail={t("fleet.chooseWhereWorkStartsOnEachMachine")}
      >
        <ProjectPicker
          scope={scope}
          label={t("fleet.projectDefault")}
          canSelect={writable}
          canManageProjects={writable}
        />
      </SettingsCard>
      {!personal && auth.organizationAdmin && (
        <Connections
          org={org}
          workspace={workspace}
          tenancy={tenancy}
          modes={capabilities}
          account={account}
          embedded
          connect={{ open: connectOpen, change: setConnectOpen }}
          {...(canEnroll ? { local: () => setEnroll(true) } : {})}
        />
      )}
      {canManage && (
        <DispatchGroups
          scope={scope}
          editable={writable}
          machines={attached.data ?? []}
        />
      )}
      {openSetup && (
        <EnrollMachine
          scope={scope}
          workspaceName={workspace.name}
          canAttach={writable}
          modes={capabilities}
          close={() => {
            setEnroll(false);
            if (search.has("setup")) {
              const next = new URLSearchParams(search);
              next.delete("setup");
              setSearch(next, { replace: true });
            }
            refresh();
          }}
        />
      )}
    </div>
  );
}
