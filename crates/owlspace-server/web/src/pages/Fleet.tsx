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
  Skeleton,
} from "../components/ui/Primitives";
import { useAction } from "../components/ui/action";
import {
  canManageWorkspace,
  isReadOnly,
  WorkspaceHeading,
  type WorkspaceProps,
} from "./Workspace";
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
  const [reveal, setReveal] = useState<Reveal | null>(null);
  const [issuing, setIssuing] = useState(false);
  if (reveal) return <SecretReveal reveal={reveal} close={close} />;
  return (
    <Dialog title="Enroll a Machine" open close={close} dismissible={!issuing}>
      <p>
        Generate a one-time enrollment token, then run the setup command on the
        Machine you want to connect. Local harnesses run as that Machine’s OS
        user.
      </p>
      <VerifiedForm
        onPendingChange={setIssuing}
        local={localOnly(modes)}
        label="Generate enrollment token"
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
            label: "Machine enrollment token",
            value: data.code,
            command: `owlspace enroll ${location.origin} --profile default`,
            detail:
              "Paste the token into the hidden prompt, or use --token-stdin with a secure input source. Local harnesses run as the OS user.",
          });
        }}
      >
        {canAttach && (
          <label className="row scope-choice">
            <input type="checkbox" name="attach" />
            <span>Attach to {workspaceName} at enrollment</span>
          </label>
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
                ? "Local Machine"
                : "Managed service"}
            </p>
          </div>
        </div>
        <div className="row operation-wrap machine-status">
          <Pill tone={machine.credential_active ? "neutral" : "warning"}>
            {machine.credential_active
              ? "Presence unknown"
              : "Credential revoked"}
          </Pill>
        </div>
      </header>
      <div className="stack fleet-machine-body">
        <div className="row spread operation-wrap">
          <div className="row operation-wrap">
            <span className="muted">Visible Workspaces</span>
            {workspaces.length ? (
              workspaces.map((name, index) => <Pill key={index}>{name}</Pill>)
            ) : (
              <span className="muted">None attached</span>
            )}
          </div>
          {manageable && (
            <div className="row operation-wrap">
              {attached ? (
                <Button onClick={() => setConfirm("detach")}>
                  Detach Workspace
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
                    {action.pending ? "Attaching…" : "Attach to Workspace"}
                  </Button>
                )
              )}
              {machine.credential_active && (
                <Button variant="quiet" onClick={() => setConfirm("revoke")}>
                  Revoke Machine credential
                </Button>
              )}
            </div>
          )}
        </div>
        <ErrorState error={action.error} />
        <ObservedHarnesses observed={machine.observed_runtime_capabilities} />
        {attached && (
          <>
            {binding.isPending && <Skeleton label="Loading Agents" />}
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
                  ? "Hide Machine instructions"
                  : "Machine instructions"}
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
              ? "Revoke Machine credential?"
              : "Detach Machine?"
          }
          label={
            confirm === "revoke" ? "Revoke credential" : "Detach Workspace"
          }
          detail={
            confirm === "revoke"
              ? `“${machine.name}” will lose its connection credential across this Organization.`
              : `Detach “${machine.name}” from ${workspaceName} and remove its Agents in this Workspace.`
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
  capabilities,
}: WorkspaceProps & { capabilities: AuthModes }) {
  const [search, setSearch] = useSearchParams();
  const [enroll, setEnroll] = useState(false);
  const scope = { org: org.organization_id, workspace: workspace.workspace_id };
  const writable =
    !isReadOnly(org, workspace) &&
    org.role !== "viewer" &&
    workspace.effective_role !== "viewer";
  const canEnroll = !org.suspended && org.role !== "viewer";
  const canManage = canManageWorkspace(org, workspace);
  const openSetup = canEnroll && (enroll || search.get("setup") === "1");
  const orgMachines = useQuery({
    queryKey: ["organization-machines", scope.org],
    enabled: org.role !== "viewer",
    queryFn: async ({ signal }) =>
      required(
        await api.GET("/api/browser/organizations/{org}/machines", {
          params: { path: { org: scope.org } },
          signal,
        }),
      ),
  });
  const attached = useQuery(workspaceMachineOptions(scope));
  const otherWorkspaces = org.workspaces.filter(
    (candidate) => candidate.workspace_id !== scope.workspace,
  );
  const otherBindings = useQueries({
    queries: otherWorkspaces.map((candidate) =>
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
  const machines = [
    ...(attached.data ?? []),
    ...(orgMachines.data ?? []).filter(
      (machine) => !attachedIds.has(machine.machine_id),
    ),
  ];
  const pending =
    attached.isPending || (org.role !== "viewer" && orgMachines.isPending);
  const errors =
    attached.error ??
    orgMachines.error ??
    otherBindings.find((binding) => binding.isError)?.error;
  return (
    <div className="operations-page">
      <WorkspaceHeading
        title="Fleet"
        detail={`Connect Machines and manage the Agents that run in ${workspace.name}.`}
      >
        {canEnroll && (
          <Button variant="primary" onClick={() => setEnroll(true)}>
            Enroll a Machine
          </Button>
        )}
      </WorkspaceHeading>
      <section className="operation-section" aria-label="Machines">
        <header className="row spread operation-wrap operation-section-head">
          <div>
            <h2>Machines</h2>
            <p className="muted">
              {org.name} / {workspace.name}
            </p>
          </div>
          {!pending && <Pill>{machines.length} visible</Pill>}
        </header>
        <ErrorState
          error={errors}
          again={() => {
            refresh();
            otherBindings.forEach((binding) => void binding.refetch());
          }}
        />
        {pending && <Skeleton label="Loading Machines" />}
        {!pending && !errors && machines.length === 0 && (
          <EmptyState
            title="No visible Machines"
            detail={
              canEnroll
                ? "Enroll a Machine from your terminal, then attach it here to register Agents."
                : "Machines attached to this Workspace appear here when you have access."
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
      <section className="operation-section" aria-label="Local projects">
        <header className="operation-section-head">
          <h2>Local projects</h2>
          <p className="muted">Choose where work starts on each Machine.</p>
        </header>
        <ProjectPicker
          scope={scope}
          label="Workspace default project"
          canSelect={writable}
          canManageProjects={writable}
        />
      </section>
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
