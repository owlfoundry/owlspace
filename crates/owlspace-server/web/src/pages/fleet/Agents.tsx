import { ValidationError } from "../../i18n/validation-error.ts";
import { useLocale } from "../../i18n/provider";
import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { api, ensureOk, required, type Schema } from "../../api/session";
import {
  authorizedData,
  ConfirmAction,
  localOnly,
  SecretReveal,
  VerifiedForm,
  type AuthModes,
  type Reveal,
} from "../../components/ui/Operations";
import {
  Button,
  Dialog,
  ErrorState,
  Field,
  Input,
  Skeleton,
  Textarea,
  ToggleSwitch,
} from "../../components/ui";
import { field, useAction } from "../../components/ui/action";
import {
  AgentIdentity,
  AgentRuntime,
  type AgentPath,
  type BindingPath,
} from "./Runtime";

export function SchedulingInstructions({
  path,
  edit,
}: {
  path: BindingPath | AgentPath;
  edit: boolean;
}) {
  const { t } = useLocale();
  const instruction = useQuery({
    queryKey: ["fleet-instructions", path],
    queryFn: async ({ signal }) =>
      required(
        "agent" in path
          ? await api.GET(
              "/api/browser/organizations/{org}/workspaces/{workspace}/machines/{machine}/agents/{agent}/instructions",
              { params: { path }, signal },
            )
          : await api.GET(
              "/api/browser/organizations/{org}/workspaces/{workspace}/machines/{machine}/instructions",
              { params: { path }, signal },
            ),
      ),
  });
  const save = useAction();
  return (
    <section className="stack">
      <div>
        <h3>{t("agents.schedulingInstructions")}</h3>
        <p className="muted">
          {t("fleet.instructionsFor", {
            target: t(
              "agent" in path
                ? "discussions.agent"
                : "agents.machineInThisWorkspace",
            ),
          })}
        </p>
      </div>
      {instruction.isPending && (
        <Skeleton label={t("agents.loadingInstructions")} />
      )}
      <ErrorState
        error={instruction.error}
        again={() => void instruction.refetch()}
      />
      {instruction.data &&
        (edit ? (
          <form
            className="stack"
            key={instruction.data.instructions}
            onSubmit={(event) => {
              event.preventDefault();
              const instructions = field(
                new FormData(event.currentTarget),
                "instructions",
              );
              void save.run(async () => {
                ensureOk(
                  ("agent" in path
                    ? await api.PUT(
                        "/api/browser/organizations/{org}/workspaces/{workspace}/machines/{machine}/agents/{agent}/instructions",
                        { params: { path }, body: { instructions } },
                      )
                    : await api.PUT(
                        "/api/browser/organizations/{org}/workspaces/{workspace}/machines/{machine}/instructions",
                        { params: { path }, body: { instructions } },
                      )
                  ).response,
                );
                await instruction.refetch();
              });
            }}
          >
            <Field
              label={
                "agent" in path
                  ? t("settings.agentInstructions")
                  : t("fleet.machineInstructions")
              }
            >
              <Textarea
                name="instructions"
                rows={4}
                maxLength={16000}
                defaultValue={instruction.data.instructions}
              />
            </Field>
            <ErrorState error={save.error} />
            <Button type="submit" disabled={save.pending}>
              {save.pending ? t("auth.saving") : t("agents.saveInstructions")}
            </Button>
          </form>
        ) : (
          <p className="instructions-read">
            {instruction.data.instructions ||
              t("agents.noInstructionsConfigured")}
          </p>
        ))}
    </section>
  );
}

const permissions = [
  { value: "read", label: "fleet.permissionRead" },
  { value: "write", label: "fleet.permissionWrite" },
  { value: "automation_write", label: "fleet.permissionAutomation" },
  { value: "dispatch", label: "fleet.permissionDispatch" },
] as const;

export function RegisterAgent({
  path,
  machine,
  modes,
  close,
  refresh,
}: {
  path: BindingPath;
  machine: string;
  modes: AuthModes;
  close: () => void;
  refresh: () => void;
}) {
  const { t } = useLocale();
  const [agentId] = useState(() => crypto.randomUUID());
  const [reveal, setReveal] = useState<Reveal | null>(null);
  const [issuing, setIssuing] = useState(false);
  if (reveal) return <SecretReveal reveal={reveal} close={close} />;
  return (
    <Dialog
      title={t("agents.registerAgent")}
      open
      close={close}
      dismissible={!issuing}
    >
      <p className="muted">
        {t("fleet.registerForMachine", { name: machine })}
      </p>
      <VerifiedForm
        onPendingChange={setIssuing}
        label={t("agents.registerAgent")}
        local={localOnly(modes)}
        onSubmit={async (form) => {
          const name = field(form, "name").trim();
          if (!name) throw new ValidationError("validation.agentName");
          const { agent_id, credential } = authorizedData(
            await api.POST(
              "/api/browser/organizations/{org}/workspaces/{workspace}/machines/{machine}/agents",
              {
                params: { path },
                body: {
                  name,
                  agent_id: agentId,
                  permissions: permissions
                    .filter(({ value }) =>
                      form.getAll("permissions").includes(value),
                    )
                    .map(({ value }) => value),
                },
              },
            ),
          );
          setReveal({
            label: t("cloud.agentCredential"),
            value: credential,
            command: `owlspace integrate connect --profile default --workspace ${path.workspace} --agent ${agent_id}`,
            detail: t("agents.onTheMachineRunOwlspaceIntegrateDiscover"),
          });
          refresh();
        }}
      >
        {(pending) => (
          <fieldset className="operation-fieldset stack" disabled={pending}>
            <Field label={t("cloud.agentName")}>
              <Input
                name="name"
                placeholder={t("agents.eGReleaseAssistant")}
                maxLength={128}
                required
              />
            </Field>
            <fieldset className="scope-choices">
              <legend>{t("agents.agentPermissions")}</legend>
              {permissions.map(({ value, label }) => (
                <label key={value} className="row scope-choice">
                  <ToggleSwitch
                    name="permissions"
                    value={value}
                    defaultChecked={value === "read"}
                  />
                  {t(label)}
                </label>
              ))}
            </fieldset>
          </fieldset>
        )}
      </VerifiedForm>
    </Dialog>
  );
}

function AgentRow({
  path,
  agent,
  observedMachine,
  edit,
  refresh,
}: {
  path: AgentPath;
  agent: Schema<"AgentRegistration">;
  observedMachine?:
    Schema<"ObservedMachineRuntimeCapabilities"> | null | undefined;
  edit: boolean;
  refresh: () => Promise<unknown>;
}) {
  const { t } = useLocale();
  const [expanded, setExpanded] = useState(false);
  const [confirm, setConfirm] = useState<"revoke" | "remove" | null>(null);
  return (
    <li className="fleet-agent">
      <div className="row spread operation-wrap">
        <AgentIdentity agent={agent} />
        <Button
          aria-expanded={expanded}
          aria-label={t("fleet.settingsForAgent", { name: agent.name })}
          onClick={() => setExpanded(!expanded)}
        >
          {expanded ? t("agents.hideSettings") : t("agents.settings")}
        </Button>
      </div>
      {expanded && (
        <div className="stack agent-management">
          <div className="row spread operation-wrap">
            <p className="muted">
              {t("agents.agentId")} <code dir="ltr">{agent.agent_id}</code>
            </p>
            {edit && (
              <div className="row operation-wrap">
                {agent.credential_active && (
                  <Button variant="quiet" onClick={() => setConfirm("revoke")}>
                    {t("agents.revokeAgentCredential")}
                  </Button>
                )}
                <Button variant="quiet" onClick={() => setConfirm("remove")}>
                  {t("agents.removeAgent")}
                </Button>
              </div>
            )}
          </div>
          <AgentRuntime
            key={JSON.stringify(agent.desired_runtime_config ?? null)}
            path={path}
            agent={agent}
            observedMachine={observedMachine}
            edit={edit}
            refresh={refresh}
          />
          <SchedulingInstructions path={path} edit={edit} />
        </div>
      )}
      {confirm && (
        <ConfirmAction
          title={
            confirm === "revoke"
              ? t("cloudAgents.revokeAgentCredential")
              : t("agents.removeAgent2")
          }
          label={
            confirm === "revoke" ? t("cloud.revoke") : t("agents.removeAgent")
          }
          detail={
            confirm === "revoke"
              ? t("fleet.revokeAgentWarning", { name: agent.name })
              : t("fleet.removeAgentWarning", { name: agent.name })
          }
          close={() => setConfirm(null)}
          perform={async () => {
            ensureOk(
              (confirm === "revoke"
                ? await api.DELETE(
                    "/api/browser/organizations/{org}/workspaces/{workspace}/machines/{machine}/agents/{agent}/credential",
                    { params: { path } },
                  )
                : await api.DELETE(
                    "/api/browser/organizations/{org}/workspaces/{workspace}/machines/{machine}/agents/{agent}",
                    { params: { path } },
                  )
              ).response,
            );
            await refresh();
          }}
        />
      )}
    </li>
  );
}

export function machineBindingOptions(path: BindingPath) {
  return {
    queryKey: ["machine-binding", path],
    queryFn: async ({ signal }: { signal: AbortSignal }) =>
      required(
        await api.GET(
          "/api/browser/organizations/{org}/workspaces/{workspace}/machines/{machine}",
          { params: { path }, signal },
        ),
      ),
  };
}

export function MachineAgents({
  path,
  machine,
  binding,
  edit,
  modes,
  refresh,
}: {
  path: BindingPath;
  machine: Schema<"MachineRegistration">;
  binding: Schema<"WorkspaceMachine">;
  edit: boolean;
  modes: AuthModes;
  refresh: () => Promise<unknown>;
}) {
  const { t } = useLocale();
  const [register, setRegister] = useState(false);
  const canRegister =
    edit && machine.credential_active && machine.kind === "local_daemon";
  return (
    <section className="stack machine-agents">
      <div className="row spread operation-wrap">
        <h3>
          {t("agents.agents")}{" "}
          <span className="muted">· {binding.agents.length}</span>
        </h3>
        {canRegister && (
          <Button onClick={() => setRegister(true)}>
            {t("agents.registerAgent")}
          </Button>
        )}
      </div>
      {binding.agents.length === 0 ? (
        <p className="muted">{t("agents.noAgentsRegisteredOnThisMachineIn")}</p>
      ) : (
        <ul className="operation-list agent-list">
          {binding.agents.map((agent) => (
            <AgentRow
              key={agent.agent_id}
              agent={agent}
              path={{ ...path, agent: agent.agent_id }}
              observedMachine={machine.observed_runtime_capabilities}
              edit={edit}
              refresh={refresh}
            />
          ))}
        </ul>
      )}
      {register && (
        <RegisterAgent
          path={path}
          machine={machine.name}
          modes={modes}
          close={() => setRegister(false)}
          refresh={() => void refresh()}
        />
      )}
    </section>
  );
}
