import {
  useNavigationDraft,
  useNavigationLock,
} from "../../components/ui/navigation-lock";
import { accessLost, readable } from "../../api/workspace";
import {
  agentConnectCommand,
  agentConnectionPrompt,
  availableHarnesses,
  initialHarness,
} from "../../api/runtime-commands";
import { codeLabel } from "../../i18n/labels";
import type { ReactNode } from "react";
import { ValidationError } from "../../i18n/validation-error.ts";
import { useLocale } from "../../i18n/provider";
import { useQuery } from "@tanstack/react-query";
import { useEffect, useId, useLayoutEffect, useRef, useState } from "react";
import { api, ensureOk, required, type Schema } from "../../api/session";
import {
  authorizedData,
  ConfirmAction,
  OperationForm,
} from "../../components/ui/Operations";
import {
  Button,
  CodeBlock,
  Dialog,
  ErrorState,
  Field,
  Icon,
  Input,
  Skeleton,
  Pill,
  Textarea,
  Checkbox,
  Select,
  Option,
} from "../../components/ui";
import { field, useAction } from "../../components/ui/action";
import {
  AgentRuntime,
  ObservedHarnesses,
  runtimeName,
  type AgentPath,
  type BindingPath,
} from "./Runtime";
import { CopyAgentInstructions } from "./CopyAgentInstructions";
import {
  deriveAgentOnboardingState,
  startVisibilityPolling,
  type AgentOnboardingState,
} from "./onboarding-state";

export function SchedulingInstructions({
  path,
  edit,
  floatingSaveBar = false,
  rows = 5,
  onSaved,
}: {
  path: BindingPath | AgentPath;
  edit: boolean;
  floatingSaveBar?: boolean;
  rows?: number;
  onSaved?: (() => void) | undefined;
}) {
  return (
    <InstructionsEditor
      key={JSON.stringify([
        path.org,
        path.workspace,
        path.machine,
        "agent" in path ? path.agent : null,
      ])}
      path={path}
      edit={edit}
      floatingSaveBar={floatingSaveBar}
      rows={rows}
      onSaved={onSaved}
    />
  );
}

export function schedulingInstructionsOptions(path: BindingPath | AgentPath) {
  return {
    queryKey: ["fleet-instructions", path],
    meta: { clearOnAccessLoss: true },
    queryFn: async ({ signal }: { signal: AbortSignal }) =>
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
  };
}

export async function updateSchedulingInstructions(
  path: BindingPath | AgentPath,
  instructions: string,
) {
  const body = { instructions };
  const { response } =
    "agent" in path
      ? await api.PUT(
          "/api/browser/organizations/{org}/workspaces/{workspace}/machines/{machine}/agents/{agent}/instructions",
          { params: { path }, body },
        )
      : await api.PUT(
          "/api/browser/organizations/{org}/workspaces/{workspace}/machines/{machine}/instructions",
          { params: { path }, body },
        );
  ensureOk(response);
}

let nextMachineInstructionsSessionId = 1;
export function createMachineInstructionsSessionId() {
  return nextMachineInstructionsSessionId++;
}

function useInstructionsController({
  path,
  edit,
  editSessionId,
  saveInstructions = updateSchedulingInstructions,
  onSaved,
  onSavedSession,
}: {
  path: BindingPath | AgentPath;
  edit: boolean;
  editSessionId?: number | undefined;
  saveInstructions?: (
    _path: BindingPath | AgentPath,
    _instructions: string,
  ) => Promise<void>;
  onSaved?: (() => void) | undefined;
  onSavedSession?: ((_sessionId: number) => void) | undefined;
}) {
  const instruction = useQuery(schedulingInstructionsOptions(path));
  const data = readable(instruction);
  const [draftState, setDraftState] = useState<{
    sessionId: number | undefined;
    value: string | undefined;
  }>({ sessionId: editSessionId, value: undefined });
  const draft =
    draftState.sessionId === editSessionId ? draftState.value : undefined;
  const setDraft = (value: string | undefined) =>
    setDraftState({ sessionId: editSessionId, value });

  const mountedRef = useRef(true);
  const sessionRef = useRef(editSessionId);
  sessionRef.current = editSessionId;
  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const [saveState, setSaveState] = useState<{
    sessionId: number | undefined;
    pending: boolean;
    error: unknown;
  }>({ sessionId: editSessionId, pending: false, error: null });
  const pending = saveState.pending && saveState.sessionId === editSessionId;
  const error = saveState.sessionId === editSessionId ? saveState.error : null;

  const denied = accessLost(instruction.error);
  useEffect(() => {
    if (denied || !edit)
      setDraftState({ sessionId: editSessionId, value: undefined });
  }, [denied, edit, editSessionId]);

  const dirty =
    edit &&
    data !== undefined &&
    draft !== undefined &&
    draft !== data.instructions;
  useNavigationDraft(dirty, "machine");
  useNavigationLock(pending);

  function submit(instructions: string) {
    if (!dirty || pending) return;
    const submittedSessionId = editSessionId;
    setSaveState({
      sessionId: submittedSessionId,
      pending: true,
      error: null,
    });
    const isCurrent = () =>
      mountedRef.current && sessionRef.current === submittedSessionId;
    void (async () => {
      try {
        await saveInstructions(path, instructions);
        await instruction.refetch().catch(() => undefined);
        if (!isCurrent()) return;
        setDraftState({ sessionId: submittedSessionId, value: undefined });
        setSaveState({
          sessionId: submittedSessionId,
          pending: false,
          error: null,
        });
        if (submittedSessionId !== undefined)
          onSavedSession?.(submittedSessionId);
        onSaved?.();
      } catch (err) {
        if (!isCurrent()) return;
        setSaveState({
          sessionId: submittedSessionId,
          pending: false,
          error: err,
        });
      }
    })();
  }

  return {
    instruction,
    data,
    draft,
    setDraft,
    dirty,
    pending,
    error,
    submit,
  };
}

function InstructionsSectionBody({
  path,
  edit,
  floatingSaveBar = false,
  rows = 5,
  controller,
}: {
  path: BindingPath | AgentPath;
  edit: boolean;
  floatingSaveBar?: boolean;
  rows?: number;
  controller: ReturnType<typeof useInstructionsController>;
}) {
  const { t } = useLocale();
  const heading = useId();
  const { instruction, data, draft, setDraft, dirty, pending, error, submit } =
    controller;
  return (
    <section className="scheduling-instructions">
      <h2 id={heading}>
        {t(
          "agent" in path
            ? "settings.agentInstructions"
            : "fleet.machineInstructions",
        )}
      </h2>
      <p id={`${heading}-hint`} className="muted">
        {t(
          "agent" in path
            ? "fleet.agentInstructionScope"
            : "fleet.machineInstructionScope",
        )}
      </p>
      {instruction.isPending && (
        <Skeleton label={t("agents.loadingInstructions")} />
      )}
      <ErrorState
        error={instruction.error}
        again={() => void instruction.refetch()}
      />
      {data &&
        (edit ? (
          <form
            className="stack instructions-form"
            onSubmit={(event) => {
              event.preventDefault();
              if (!dirty || pending) return;
              submit(draft ?? data.instructions);
            }}
          >
            <Textarea
              aria-labelledby={heading}
              aria-describedby={`${heading}-hint`}
              name="instructions"
              rows={rows}
              placeholder={t(
                "agent" in path ? "fleet.agentExample" : "fleet.machineExample",
              )}
              maxLength={16000}
              disabled={pending}
              value={draft ?? data.instructions}
              onChange={(event) => setDraft(event.currentTarget.value)}
            />
            <ErrorState error={error} />
            {floatingSaveBar ? (
              (dirty || pending) && (
                <div className="drawer-save-bar" role="region">
                  <span className="muted">{t("agents.unsavedChanges")}</span>
                  <div className="row">
                    <Button
                      variant="quiet"
                      size="sm"
                      disabled={pending}
                      onClick={() => setDraft(undefined)}
                    >
                      {t("agents.discardChanges")}
                    </Button>
                    <Button
                      type="submit"
                      variant="primary"
                      size="sm"
                      disabled={!dirty || pending}
                    >
                      {pending
                        ? t("auth.saving")
                        : t("agents.saveInstructions")}
                    </Button>
                  </div>
                </div>
              )
            ) : (
              <Button
                type="submit"
                variant={dirty ? "primary" : "secondary"}
                disabled={!dirty || pending}
              >
                {pending ? t("auth.saving") : t("agents.saveInstructions")}
              </Button>
            )}
          </form>
        ) : (
          <p className="instructions-read">
            {data.instructions || t("agents.noInstructionsConfigured")}
          </p>
        ))}
    </section>
  );
}

function InstructionsEditor({
  path,
  edit,
  floatingSaveBar = false,
  rows = 5,
  onSaved,
}: {
  path: BindingPath | AgentPath;
  edit: boolean;
  floatingSaveBar?: boolean;
  rows?: number;
  onSaved?: (() => void) | undefined;
}) {
  const controller = useInstructionsController({ path, edit, onSaved });
  return (
    <InstructionsSectionBody
      path={path}
      edit={edit}
      floatingSaveBar={floatingSaveBar}
      rows={rows}
      controller={controller}
    />
  );
}

export function MachineInstructionsDialog({
  editSessionId,
  path,
  title,
  rows = 6,
  closeSession,
  saveInstructions = updateSchedulingInstructions,
}: {
  editSessionId: number;
  path: BindingPath;
  title?: string | undefined;
  rows?: number;
  closeSession: (_sessionId: number) => void;
  saveInstructions?: (
    _path: BindingPath | AgentPath,
    _instructions: string,
  ) => Promise<void>;
}) {
  const { t } = useLocale();
  const [confirmSessionId, setConfirmSessionId] = useState<number | null>(null);
  const controller = useInstructionsController({
    path,
    edit: true,
    editSessionId,
    saveInstructions,
    onSavedSession: (savedSessionId) => {
      setConfirmSessionId(null);
      closeSession(savedSessionId);
    },
  });
  const confirmingDiscard =
    !controller.pending &&
    controller.dirty &&
    confirmSessionId === editSessionId;
  const requestClose = () => {
    if (controller.pending) return;
    if (controller.dirty) {
      setConfirmSessionId(editSessionId);
      return;
    }
    setConfirmSessionId(null);
    closeSession(editSessionId);
  };
  return (
    <>
      <Dialog
        open
        title={title ?? t("fleet.machineInstructions")}
        close={requestClose}
        dismissible={!controller.pending}
        dismissOnBackdrop={false}
      >
        <InstructionsSectionBody
          path={path}
          edit
          rows={rows}
          controller={controller}
        />
      </Dialog>
      {confirmingDiscard && (
        <Dialog
          open
          title={t("context.discard")}
          close={() => setConfirmSessionId(null)}
        >
          <p>{t("context.leaveDetail")}</p>
          <div className="row operation-actions">
            <Button onClick={() => setConfirmSessionId(null)}>
              {t("common.cancel")}
            </Button>
            <Button
              variant="danger"
              onClick={() => {
                setConfirmSessionId(null);
                closeSession(editSessionId);
              }}
            >
              {t("context.discard")}
            </Button>
          </div>
        </Dialog>
      )}
    </>
  );
}

export function InheritedMachineInstructionsSummary({
  path,
  machineName,
  workspaceName,
  editable,
}: {
  path: BindingPath;
  machineName: string;
  workspaceName: string;
  editable: boolean;
}) {
  const { t } = useLocale();
  const [editSessionId, setEditSessionId] = useState<number | null>(null);
  const query = useQuery(schedulingInstructionsOptions(path));
  const data = readable(query);
  return (
    <section className="inherited-instructions-card">
      <div className="inherited-instructions-head">
        <div className="inherited-instructions-title">
          <h3>{t("agents.inheritedMachineInstructions")}</h3>
          <small className="muted">
            {t("agents.inheritedMachineInstructionsScope", {
              machine: machineName,
              workspace: workspaceName,
            })}
          </small>
        </div>
        {editable && (
          <Button
            variant="quiet"
            size="sm"
            onClick={() =>
              setEditSessionId(createMachineInstructionsSessionId())
            }
          >
            {t("agents.editMachineInstructions")}
          </Button>
        )}
      </div>
      {query.isPending && <Skeleton label={t("agents.loadingInstructions")} />}
      <ErrorState error={query.error} again={() => void query.refetch()} />
      {data && (
        <p
          className={
            data.instructions
              ? "instructions-read inherited-instructions-body"
              : "muted inherited-instructions-empty"
          }
        >
          {data.instructions || t("agents.noMachineInstructions")}
        </p>
      )}
      {editable && editSessionId !== null && (
        <MachineInstructionsDialog
          key={editSessionId}
          editSessionId={editSessionId}
          path={path}
          rows={6}
          closeSession={(sessionId) =>
            setEditSessionId((current) =>
              current === sessionId ? null : current,
            )
          }
        />
      )}
    </section>
  );
}

function HarnessPicker({
  harnesses,
  disabled,
}: {
  harnesses: readonly string[];
  disabled: boolean;
}) {
  if (harnesses.length <= 1) return null;
  return <HarnessField harnesses={harnesses} disabled={disabled} />;
}

function HarnessField({
  harnesses,
  disabled,
}: {
  harnesses: readonly string[];
  disabled: boolean;
}) {
  const { t } = useLocale();
  const [selection, setSelection] = useState("");
  return (
    <Field label={t("runtime.fieldHarness")}>
      <Select
        name="harness"
        controlSize="full"
        value={selection}
        onValueChange={setSelection}
        disabled={disabled}
      >
        <Option value="">{t("runtime.autoDetectHarness")}</Option>
        {harnesses.map((harness) => (
          <Option key={harness} value={harness}>
            {runtimeName(harness)}
          </Option>
        ))}
      </Select>
    </Field>
  );
}

type IssuedConnection = { path: AgentPath; code: string; harness: string };

function useAgentConnectionStatus(
  reveal: IssuedConnection | undefined,
  refresh: () => unknown,
) {
  const bindingPath: BindingPath = reveal
    ? {
        org: reveal.path.org,
        workspace: reveal.path.workspace,
        machine: reveal.path.machine,
      }
    : { org: "", workspace: "", machine: "" };
  const binding = useQuery({
    ...machineBindingOptions(bindingPath),
    enabled: Boolean(reveal),
    refetchOnWindowFocus: false,
  });
  const agent = reveal
    ? readable(binding)?.agents.find(
        (row) => row.agent_id === reveal.path.agent,
      )
    : undefined;
  const state = deriveAgentOnboardingState({
    codeIssued: Boolean(reveal),
    agent,
  });
  const manualRefresh = useAction();
  const refetchRef = useRef(binding.refetch);
  refetchRef.current = binding.refetch;
  const refreshRef = useRef(refresh);
  refreshRef.current = refresh;
  const syncedCode = useRef<string | undefined>(undefined);

  useEffect(() => {
    if (!state.shouldPoll) return;
    return startVisibilityPolling({
      poll: () => refetchRef.current(),
    });
  }, [state.shouldPoll]);

  useEffect(() => {
    if (!reveal || !state.connected) return;
    if (syncedCode.current === reveal.code) return;
    syncedCode.current = reveal.code;
    void refreshRef.current();
  }, [reveal, state.connected]);

  const refreshNow = () => {
    void manualRefresh.run(async () => {
      await refetchRef.current();
    });
  };

  return {
    state,
    agent,
    error: manualRefresh.error ?? binding.error,
    refreshing: manualRefresh.pending,
    refreshNow,
  };
}

function ConnectionInstructions({
  connection,
  status,
  agent,
  error,
  refreshing,
  onRefresh,
  warn,
  cancelWarn,
  confirmClose,
  close,
}: {
  connection: IssuedConnection;
  status: AgentOnboardingState;
  agent: Schema<"AgentRegistration"> | undefined;
  error: unknown;
  refreshing: boolean;
  onRefresh: () => void;
  warn: boolean;
  cancelWarn: () => void;
  confirmClose: () => void;
  close: () => void;
}) {
  const { t } = useLocale();
  const { path, code, harness } = connection;
  const { machine, workspace, agent: agentId } = path;
  const statusTone =
    status.phase === "online"
      ? "connected"
      : status.phase === "connected"
        ? "enrolled"
        : "waiting";
  return (
    <div className="stack">
      {!status.connected && (
        <p className="muted onboarding-lead">{t("secrets.copyNow")}</p>
      )}
      <div className="onboarding-paths">
        <section className="onboarding-panel" aria-label={t("secrets.command")}>
          <div className="onboarding-panel-head">
            <h3>{t("runtime.terminal")}</h3>
          </div>
          <p className="muted onboarding-note">
            {t("fleet.runOnTargetMachine")}
          </p>
          <CodeBlock
            code={agentConnectCommand(
              machine,
              workspace,
              agentId,
              code,
              harness,
            )}
          />
        </section>
        <CopyAgentInstructions
          prompt={agentConnectionPrompt(
            machine,
            workspace,
            agentId,
            code,
            harness,
          )}
          detail={t("runtime.connectAgentInstructions")}
          primary={!status.connected}
        />
      </div>
      <section
        className="onboarding-status"
        data-state={statusTone}
        role="status"
        aria-live="polite"
      >
        {status.phase === "waiting" ? (
          <div className="onboarding-status-row">
            <div className="onboarding-status-copy-group">
              <span className="onboarding-dot" aria-hidden="true" />
              <div className="onboarding-status-text">
                <strong>{t("runtime.waitingForAgentConnection")}</strong>
              </div>
            </div>
            <Button size="sm" pending={refreshing} onClick={onRefresh}>
              {t("runtime.refreshStatus")}
            </Button>
          </div>
        ) : (
          <>
            <div className="onboarding-status-row">
              <div className="onboarding-status-identity">
                <Icon name="check" className="onboarding-status-icon" />
                <strong>
                  <bdi>{agent?.name ?? agentId.slice(0, 8)}</bdi>
                </strong>
                <Pill
                  tone={
                    status.presence === "online" || status.presence === "busy"
                      ? "success"
                      : "neutral"
                  }
                >
                  {codeLabel(t, status.presence ?? "offline")}
                </Pill>
              </div>
              {status.phase === "connected" && (
                <Button size="sm" pending={refreshing} onClick={onRefresh}>
                  {t("runtime.refreshStatus")}
                </Button>
              )}
            </div>
            <p className="onboarding-status-copy">
              {status.phase === "online"
                ? t("runtime.agentConnectedReady")
                : t("runtime.agentConnectedWaitingOnline")}
            </p>
          </>
        )}
      </section>
      <ErrorState error={error} again={onRefresh} />
      {warn ? (
        <CodeCloseWarning cancel={cancelWarn} close={confirmClose} />
      ) : (
        <div className="form-actions">
          <Button
            variant={status.connected ? "primary" : "secondary"}
            onClick={close}
          >
            {t("common.done")}
          </Button>
        </div>
      )}
    </div>
  );
}

function ConnectCodeDialog({
  path,
  observed,
  close,
  refresh,
}: {
  path: AgentPath;
  observed: Schema<"ObservedMachineRuntimeCapabilities"> | null | undefined;
  close: () => void;
  refresh: () => Promise<unknown>;
}) {
  const { t } = useLocale();
  const harnesses = availableHarnesses(observed?.harnesses);
  const [issuing, setIssuing] = useState(false);
  const [reveal, setReveal] = useState<IssuedConnection>();
  const [warn, setWarn] = useState(false);
  const connection = useAgentConnectionStatus(reveal, refresh);
  useNavigationDraft(
    connection.state.shouldWarnOnClose,
    "machine",
    "runtime.tokenCloseWarning",
  );

  useEffect(() => {
    if (!connection.state.shouldWarnOnClose && warn) setWarn(false);
  }, [connection.state.shouldWarnOnClose, warn]);

  const exit = () =>
    connection.state.shouldWarnOnClose ? setWarn(true) : close();
  return (
    <Dialog
      title={t("runtime.connectAgent")}
      open
      close={exit}
      dismissible={!issuing}
      kind="agent-setup"
    >
      {reveal ? (
        <ConnectionInstructions
          connection={reveal}
          status={connection.state}
          agent={connection.agent}
          error={connection.error}
          refreshing={connection.refreshing}
          onRefresh={connection.refreshNow}
          warn={warn}
          cancelWarn={() => setWarn(false)}
          confirmClose={close}
          close={exit}
        />
      ) : (
        <OperationForm
          label={t("runtime.generateToken")}
          onPendingChange={setIssuing}
          alternative={(locked) => (
            <Button disabled={locked} onClick={close}>
              {t("common.cancel")}
            </Button>
          )}
          onSubmit={async (form) => {
            const { code, agent_id } = authorizedData(
              await api.POST(
                "/api/browser/organizations/{org}/workspaces/{workspace}/machines/{machine}/agents/{agent}/connect-code",
                { params: { path } },
              ),
            );
            setIssuing(false);
            setReveal({
              path: { ...path, agent: agent_id },
              code,
              harness: field(form, "harness") || initialHarness(harnesses),
            });
            void refresh();
          }}
        >
          {(locked) => (
            <>
              <p className="muted">{t("fleet.runOnTargetMachine")}</p>
              <HarnessPicker harnesses={harnesses} disabled={locked} />
            </>
          )}
        </OperationForm>
      )}
    </Dialog>
  );
}

function CodeCloseWarning({
  cancel,
  close,
}: {
  cancel: () => void;
  close: () => void;
}) {
  const { t } = useLocale();
  return (
    <div className="stack" role="alert">
      <p className="callout">{t("runtime.tokenCloseWarning")}</p>
      <div className="form-actions">
        <Button onClick={cancel}>{t("common.cancel")}</Button>
        <Button variant="danger" onClick={close}>
          {t("common.close")}
        </Button>
      </div>
    </div>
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
  observed,

  close,
  refresh,
  embed,
  onDialogState,
  nextSteps,
}: {
  path: BindingPath;
  machine: string;
  observed?: Schema<"MachineRegistration">["observed_runtime_capabilities"];

  close: () => void;
  refresh: () => void;
  embed?: (
    _content: ReactNode,
    _state: { close: () => void; locked: boolean },
  ) => ReactNode;
  nextSteps?: (_agentId: string) => ReactNode;
  onDialogState?: (_state: { close: () => void; locked: boolean }) => void;
}) {
  const { t } = useLocale();
  const [agentId] = useState(() => crypto.randomUUID());
  const harnesses = availableHarnesses(observed?.harnesses);
  const [reveal, setReveal] = useState<IssuedConnection>();
  const [issuing, setIssuing] = useState(false);
  const [warn, setWarn] = useState(false);
  const connection = useAgentConnectionStatus(reveal, refresh);
  useNavigationDraft(
    connection.state.shouldWarnOnClose,
    "machine",
    "runtime.tokenCloseWarning",
  );

  useEffect(() => {
    if (!connection.state.shouldWarnOnClose && warn) setWarn(false);
  }, [connection.state.shouldWarnOnClose, warn]);

  function exit() {
    if (connection.state.shouldWarnOnClose) setWarn(true);
    else close();
  }
  const state = { close: exit, locked: issuing };
  useLayoutEffect(() => {
    onDialogState?.(state);
  });
  const content = reveal ? (
    <>
      <ConnectionInstructions
        connection={reveal}
        status={connection.state}
        agent={connection.agent}
        error={connection.error}
        refreshing={connection.refreshing}
        onRefresh={connection.refreshNow}
        warn={warn}
        cancelWarn={() => setWarn(false)}
        confirmClose={close}
        close={exit}
      />
      {connection.state.connected && nextSteps?.(reveal.path.agent)}
    </>
  ) : (
    <>
      <p className="muted">
        {t("fleet.registerForMachine", { name: machine })}
      </p>
      {observed ? (
        <ObservedHarnesses observed={observed} />
      ) : (
        <p className="muted">{t("runtime.runtimesNotReported")}</p>
      )}
      <OperationForm
        onPendingChange={setIssuing}
        label={t("agents.registerAgent")}
        onSubmit={async (form) => {
          const name = field(form, "name").trim();
          if (!name) throw new ValidationError("validation.agentName");
          const { agent_id, code } = authorizedData(
            await api.POST(
              "/api/browser/organizations/{org}/workspaces/{workspace}/machines/{machine}/agents/connect-code",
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
            path: { ...path, agent: agent_id },
            code,
            harness: field(form, "harness") || initialHarness(harnesses),
          });
          refresh();
        }}
      >
        {(pending) => (
          <fieldset className="operation-fieldset stack" disabled={pending}>
            <Field label={t("cloud.agentName")}>
              <Input
                controlSize="full"
                name="name"
                placeholder={t("agents.eGReleaseAssistant")}
                maxLength={128}
                required
              />
            </Field>
            <HarnessPicker harnesses={harnesses} disabled={pending} />
            <fieldset className="scope-choices">
              <legend>{t("agents.agentPermissions")}</legend>
              <p className="muted scope-hint">
                {t("runtime.agentPermissionsHint")}
              </p>
              {permissions.map(({ value, label }) => (
                <label key={value} className="row scope-choice">
                  <Checkbox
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
      </OperationForm>
    </>
  );
  return embed ? (
    embed(content, { ...state, locked: issuing || !!reveal })
  ) : (
    <Dialog
      title={t("agents.registerAgent")}
      open
      close={exit}
      dismissible={!issuing}
      kind="agent-setup"
    >
      {content}
    </Dialog>
  );
}

export function LocalAgentDetails({
  path,
  agent,
  observedMachine,
  edit,
  cleanup,
  reconnect,
  floatingSaveBar = false,
  includeInstructions = true,
  refresh,
}: {
  cleanup: boolean;
  reconnect: boolean;
  path: AgentPath;
  agent: Schema<"AgentRegistration">;
  observedMachine?:
    Schema<"ObservedMachineRuntimeCapabilities"> | null | undefined;
  edit: boolean;
  floatingSaveBar?: boolean;
  includeInstructions?: boolean;
  refresh: () => Promise<unknown>;
}) {
  const { t } = useLocale();
  const [connecting, setConnecting] = useState(false);
  const [confirm, setConfirm] = useState<"revoke" | "remove" | null>(null);
  return (
    <>
      <div className="stack agent-management">
        {reconnect && !agent.credential_active && (
          <div className="agent-connect-callout row spread operation-wrap">
            <span className="muted">{t("runtime.noActiveCredential")}</span>
            <Button
              variant="primary"
              size="sm"
              onClick={() => setConnecting(true)}
            >
              {t("runtime.connectAgent")}
            </Button>
          </div>
        )}
        {includeInstructions && (
          <SchedulingInstructions
            path={path}
            edit={edit}
            floatingSaveBar={floatingSaveBar}
          />
        )}
        <AgentRuntime
          key={JSON.stringify(agent.desired_runtime_config ?? null)}
          path={path}
          agent={agent}
          observedMachine={observedMachine}
          edit={edit}
          floatingSaveBar={floatingSaveBar}
          refresh={refresh}
        />
        <section className="stack agent-access-actions">
          <h2>{t("agents.agentAccess")}</h2>
          <p className="muted">
            {t("agents.agentId")} <code dir="ltr">{agent.agent_id}</code>
          </p>
          {cleanup && (
            <div className="row operation-wrap">
              {agent.credential_active && (
                <Button
                  variant="secondary"
                  size="sm"
                  onClick={() => setConfirm("revoke")}
                >
                  {t("agents.revokeAgentCredential")}
                </Button>
              )}
              <Button
                variant="danger"
                size="sm"
                onClick={() => setConfirm("remove")}
              >
                {t("agents.removeAgent")}
              </Button>
            </div>
          )}
        </section>
      </div>
      {connecting && reconnect && (
        <ConnectCodeDialog
          path={path}
          observed={observedMachine}
          close={() => setConnecting(false)}
          refresh={refresh}
        />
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
    </>
  );
}

export function machineBindingOptions(path: BindingPath) {
  return {
    queryKey: ["machine-binding", path],
    meta: { clearOnAccessLoss: true },
    queryFn: async ({ signal }: { signal: AbortSignal }) =>
      required(
        await api.GET(
          "/api/browser/organizations/{org}/workspaces/{workspace}/machines/{machine}",
          { params: { path }, signal },
        ),
      ),
  };
}
