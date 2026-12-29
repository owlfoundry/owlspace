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
  uniqueAvailableChannel,
  availableChannelsForHarness,
} from "../../api/runtime-commands";
import { codeLabel } from "../../i18n/labels";
import type { ReactNode } from "react";
import { ValidationError } from "../../i18n/validation-error.ts";
import { useLocale } from "../../i18n/provider";
import { useQuery } from "@tanstack/react-query";
import { useEffect, useId, useLayoutEffect, useRef, useState } from "react";
import {
  api,
  ensureOk,
  queryClient,
  required,
  type Schema,
} from "../../api/session";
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
  AgentDefaultProject,
  AgentRuntime,
  ObservedHarnesses,
  RuntimeLocalGuidance,
  runtimeName,
  type AgentPath,
  type BindingPath,
} from "./Runtime";
import { AutoConnectPicker, requestAutoConnect } from "./AutoConnectPicker";
import {
  agentPermissions as permissions,
  autoHarnesses,
  isAutoHarness,
  type AutoHarness,
} from "./auto-connect";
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

function resolveSelectedRuntime(
  form: FormData,
  detected: readonly Schema<"DetectedHarness">[],
  harnesses: readonly string[],
) {
  const harness = field(form, "harness") || initialHarness(harnesses);
  if (!harness) return { harness: "", channel: "" };
  const available = availableChannelsForHarness(detected, harness);
  const chosenChannel = field(form, "channel").trim();
  if (chosenChannel && available.includes(chosenChannel)) {
    return { harness, channel: chosenChannel };
  }
  return {
    harness,
    channel: uniqueAvailableChannel(detected, harness),
  };
}

function HarnessPicker({
  detected,
  disabled,
}: {
  detected: readonly Schema<"DetectedHarness">[];
  disabled: boolean;
}) {
  const harnesses = availableHarnesses(detected);
  if (harnesses.length === 0) return null;
  const singleHarness = initialHarness(harnesses);
  if (
    singleHarness &&
    availableChannelsForHarness(detected, singleHarness).length <= 1
  ) {
    return null;
  }
  return (
    <HarnessField
      harnesses={harnesses}
      detected={detected}
      disabled={disabled}
    />
  );
}

function HarnessField({
  harnesses,
  detected,
  disabled,
}: {
  harnesses: readonly string[];
  detected: readonly Schema<"DetectedHarness">[];
  disabled: boolean;
}) {
  const { t } = useLocale();
  const singleHarness = initialHarness(harnesses);
  const [selection, setSelection] = useState(singleHarness);
  const [channelSelection, setChannelSelection] = useState("");
  const activeHarness = singleHarness || selection;
  const availableChannels = availableChannelsForHarness(
    detected,
    activeHarness,
  );
  return (
    <>
      {!singleHarness && (
        <Field
          label={t("runtime.fieldHarness")}
          hint={t("runtime.harnessSelectionHint")}
        >
          <Select
            name="harness"
            controlSize="full"
            value={selection}
            onValueChange={(next) => {
              setSelection(next);
              setChannelSelection("");
            }}
            disabled={disabled}
          >
            <Option value="">{t("runtime.autoDetectHarness")}</Option>
            {harnesses.map((harness) => {
              const channels = availableChannelsForHarness(detected, harness);
              const description = channels.length
                ? channels.join(", ")
                : t("runtime.noAvailableChannels");
              return (
                <Option key={harness} value={harness} description={description}>
                  {runtimeName(harness)}
                </Option>
              );
            })}
          </Select>
        </Field>
      )}
      {availableChannels.length > 1 && (
        <Field
          label={t("runtime.fieldChannel")}
          hint={t("runtime.channelSelectionHint")}
        >
          <Select
            name="channel"
            controlSize="full"
            value={channelSelection}
            onValueChange={setChannelSelection}
            disabled={disabled}
          >
            <Option value="">{t("runtime.autoDetectHarness")}</Option>
            {availableChannels.map((channel) => (
              <Option key={channel} value={channel}>
                {channel}
              </Option>
            ))}
          </Select>
        </Field>
      )}
    </>
  );
}

let nextConnectAttemptId = 1;
function createConnectAttemptId() {
  return nextConnectAttemptId++;
}

function selectedAutoHarness(form: FormData): AutoHarness {
  const value = field(form, "autoHarness");
  if (!isAutoHarness(value))
    throw new ValidationError("runtime.chooseAutoHarness");
  return value;
}

function ConnectionMethod({
  auto,
  setAuto,
  detected,
  disabled,
  preferred,
}: {
  auto: boolean;
  setAuto: (_auto: boolean) => void;
  detected: readonly Schema<"DetectedHarness">[];
  disabled: boolean;
  preferred?: string | null | undefined;
}) {
  const { t } = useLocale();
  const candidates = detected
    .map((entry) => entry.harness)
    .filter(isAutoHarness);
  const fallback =
    preferred && isAutoHarness(preferred)
      ? preferred
      : initialHarness(candidates);
  return (
    <>
      <Field label={t("runtime.connectionMethod")}>
        <Select
          controlSize="full"
          value={auto ? "auto" : "manual"}
          disabled={disabled}
          onValueChange={(value) => setAuto(value === "auto")}
        >
          <Option value="auto">{t("runtime.connectAutomatically")}</Option>
          <Option value="manual">{t("runtime.connectInTerminal")}</Option>
        </Select>
      </Field>
      {auto ? (
        <Field
          label={t("runtime.fieldHarness")}
          hint={t("runtime.autoConnectHarnessHint")}
        >
          <Select
            controlSize="full"
            name="autoHarness"
            defaultValue={fallback}
            disabled={disabled}
          >
            <Option value="">{t("runtime.chooseAutoHarness")}</Option>
            {autoHarnesses.map((harness) => (
              <Option key={harness} value={harness}>
                {runtimeName(harness)}
              </Option>
            ))}
          </Select>
        </Field>
      ) : (
        <HarnessPicker detected={detected} disabled={disabled} />
      )}
    </>
  );
}

async function authorizeAutoConnect(
  path: AgentPath,
  name: string,
  harness: AutoHarness,
  permissions: Schema<"AgentPermission">[] = [],
): Promise<IssuedConnection> {
  const { agent, ...binding } = path;
  const { agent_id, expires_at } = await requestAutoConnect(binding, {
    id: agent,
    name,
    harness,
    permissions,
  });
  return {
    attemptId: createConnectAttemptId(),
    path: { ...path, agent: agent_id },
    code: undefined,
    expiresAt: expires_at,
    harness,
    channel: "",
    autoHarness: harness,
    autoAgentName: name,
  };
}

type IssuedConnection = {
  attemptId: number;
  path: AgentPath;
  code: string | undefined;
  autoHarness?: AutoHarness;
  autoAgentName?: string;
  expiresAt: string;
  harness: string;
  channel: string;
  // Ephemeral record of the checkboxes submitted in this RegisterAgent wizard,
  // used solely to sharpen explanatory copy when consistent with server state.
  submittedPermissions?: readonly Schema<"AgentPermission">[] | undefined;
};

const runtimeSourceLabel = {
  local_override: "runtime.sourceLocal",
  remote_desired: "runtime.sourceRemote",
  auto_detected: "runtime.sourceAuto",
} as const;

function useAgentConnectionStatus(
  reveal: IssuedConnection | undefined,
  onClearCode: (_attemptId: number) => void,
  refresh: () => unknown,
) {
  const bindingPath: BindingPath = reveal
    ? {
        org: reveal.path.org,
        workspace: reveal.path.workspace,
        machine: reveal.path.machine,
      }
    : { org: "", workspace: "", machine: "" };
  const attemptId = reveal?.attemptId;
  const agentId = reveal?.path.agent ?? "";
  // Keyed per non-secret client attemptId under the ["machine-binding", path]
  // authority family so pre-existing cached credential_active:true snapshots or
  // late responses from a prior issuance can never scrub a freshly issued code.
  const attemptQueryKey = reveal
    ? ([
        "machine-binding",
        bindingPath,
        "connect-attempt",
        agentId,
        reveal.attemptId,
      ] as const)
    : (["machine-binding-idle"] as const);
  const binding = useQuery({
    queryKey: attemptQueryKey,
    meta: { clearOnAccessLoss: true },
    queryFn: async ({ signal }) =>
      required(
        await api.GET(
          "/api/browser/organizations/{org}/workspaces/{workspace}/machines/{machine}",
          { params: { path: bindingPath }, signal },
        ),
      ),
    enabled: Boolean(reveal),
    staleTime: 0,
    gcTime: 0,
    refetchOnWindowFocus: false,
  });

  useEffect(() => {
    if (!reveal) return;
    const key = [
      "machine-binding",
      {
        org: reveal.path.org,
        workspace: reveal.path.workspace,
        machine: reveal.path.machine,
      },
      "connect-attempt",
      reveal.path.agent,
      reveal.attemptId,
    ] as const;
    return () => {
      void queryClient.cancelQueries({ queryKey: key, exact: true });
      queryClient.removeQueries({ queryKey: key, exact: true });
    };
  }, [
    reveal?.attemptId,
    reveal?.path.org,
    reveal?.path.workspace,
    reveal?.path.machine,
    reveal?.path.agent,
  ]);

  const bindingSnapshot =
    reveal && binding.dataUpdatedAt > 0 ? readable(binding) : undefined;
  const bindingLoaded = bindingSnapshot !== undefined;
  const agent = bindingSnapshot?.agents.find(
    (row) => row.agent_id === reveal?.path.agent,
  );
  const [expiredAttempt, setExpiredAttempt] = useState<number>();
  const [activatedAttempt, setActivatedAttempt] = useState<number>();
  const wasActivated = Boolean(
    attemptId !== undefined &&
    (activatedAttempt === attemptId || agent?.credential_active),
  );
  const expired = Boolean(
    reveal &&
    attemptId !== undefined &&
    (expiredAttempt === attemptId ||
      (!agent?.credential_active &&
        !wasActivated &&
        Date.parse(reveal.expiresAt) <= Date.now())),
  );

  useEffect(() => {
    if (
      attemptId !== undefined &&
      agent?.credential_active &&
      activatedAttempt !== attemptId
    ) {
      setActivatedAttempt(attemptId);
    }
  }, [attemptId, agent?.credential_active, activatedAttempt]);

  useEffect(() => {
    if (
      !reveal ||
      attemptId === undefined ||
      agent?.credential_active ||
      wasActivated ||
      expired
    )
      return;
    const delayMs = Math.max(0, Date.parse(reveal.expiresAt) - Date.now());
    const timer = setTimeout(() => {
      setExpiredAttempt(attemptId);
    }, delayMs);
    return () => clearTimeout(timer);
  }, [reveal, attemptId, agent?.credential_active, wasActivated, expired]);

  const manualRefresh = useAction();
  const lost = accessLost(binding.error) || accessLost(manualRefresh.error);
  const state = deriveAgentOnboardingState({
    codeIssued: Boolean(reveal),
    hasCode: Boolean(reveal?.code || reveal?.autoHarness),
    wasActivated,
    agentMissing: Boolean(reveal && bindingLoaded && !agent),
    expired,
    accessLost: lost,
    agent,
  });

  const clearCodeRef = useRef(onClearCode);
  clearCodeRef.current = onClearCode;
  useEffect(() => {
    if (attemptId !== undefined && reveal?.code && state.phase !== "waiting") {
      clearCodeRef.current(attemptId);
    }
  }, [attemptId, reveal?.code, state.phase]);

  const refetchRef = useRef(binding.refetch);
  refetchRef.current = binding.refetch;
  const refreshRef = useRef(refresh);
  refreshRef.current = refresh;
  const syncedAttempt = useRef<number | undefined>(undefined);

  useEffect(() => {
    if (!state.shouldPoll) return;
    return startVisibilityPolling({
      poll: () => refetchRef.current(),
    });
  }, [state.shouldPoll]);

  useEffect(() => {
    if (attemptId === undefined || !state.connected) return;
    if (syncedAttempt.current === attemptId) return;
    syncedAttempt.current = attemptId;
    void refreshRef.current();
  }, [attemptId, state.connected]);

  const refreshNow = () => {
    void manualRefresh.run(async () => {
      await refetchRef.current();
    });
  };

  return {
    state: reveal?.autoHarness ? { ...state, shouldWarnOnClose: false } : state,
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
  regenerating,
  regenerateError,
  onRefresh,
  onRegenerate,
  warn,
  cancelWarn,
  confirmClose,
  close,
  nextSteps,
  useDialogChrome = false,
}: {
  connection: IssuedConnection;
  status: AgentOnboardingState;
  agent: Schema<"AgentRegistration"> | undefined;
  error: unknown;
  refreshing: boolean;
  regenerating?: boolean;
  regenerateError?: unknown;
  onRefresh: () => void;
  onRegenerate?: (() => void) | undefined;
  warn: boolean;
  cancelWarn: () => void;
  confirmClose: () => void;
  close: () => void;
  nextSteps?: ReactNode;
  useDialogChrome?: boolean;
}) {
  const { t } = useLocale();
  const { path, code, harness, channel, submittedPermissions } = connection;
  const { machine, workspace, agent: agentId } = path;
  const missingReadHint =
    !status.dmEligible &&
    submittedPermissions !== undefined &&
    !submittedPermissions.includes("read");
  const readOnlyHint =
    status.dmEligible &&
    status.replyEligibility === "ineligible" &&
    submittedPermissions !== undefined &&
    submittedPermissions.includes("read") &&
    !submittedPermissions.includes("write");
  const statusTone =
    status.phase === "expired" ||
    status.phase === "revoked" ||
    status.phase === "removed"
      ? status.phase
      : status.phase === "access_lost"
        ? "access_lost"
        : status.phase === "online" && status.canReply
          ? "connected"
          : status.connected
            ? "warning"
            : "waiting";
  const showCommands = status.phase === "waiting" && Boolean(code);
  const qualifyTarget = harness || status.observedHarness || undefined;
  const qualifyChannel =
    qualifyTarget && qualifyTarget === harness
      ? channel || undefined
      : status.observedChannel || undefined;
  const observedLabel = status.observedHarness
    ? `${runtimeName(status.observedHarness)}${status.observedChannel ? ` · ${status.observedChannel}` : ""}`
    : undefined;
  return (
    <div className="stack">
      {status.phase === "waiting" && connection.autoHarness && (
        <p className="muted onboarding-lead">
          {t("runtime.autoConnectWaiting", { harness: runtimeName(harness) })}
        </p>
      )}
      {showCommands && code && (
        <>
          <p className="muted onboarding-lead">{t("secrets.copyNow")}</p>
          <div className="onboarding-paths onboarding-paths--dual">
            <section
              className="onboarding-panel"
              aria-label={t("secrets.command")}
            >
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
                  channel,
                )}
                wrap
              />
            </section>
            <CopyAgentInstructions
              prompt={agentConnectionPrompt(
                machine,
                workspace,
                agentId,
                code,
                harness,
                channel,
              )}
              detail={t("runtime.connectAgentInstructions")}
              primary
              expanded
            />
          </div>
        </>
      )}
      {!(useDialogChrome && status.phase === "waiting") && (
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
          ) : status.phase === "expired" || status.phase === "revoked" ? (
            <div className="onboarding-status-row">
              <p className="onboarding-status-copy">
                {t(
                  status.phase === "revoked"
                    ? "runtime.agentConnectRevoked"
                    : connection.autoHarness
                      ? "runtime.autoConnectExpired"
                      : "runtime.agentConnectExpired",
                )}
              </p>
              {onRegenerate && (
                <Button
                  size="sm"
                  variant="primary"
                  pending={Boolean(regenerating)}
                  onClick={onRegenerate}
                >
                  {t(
                    connection.autoHarness
                      ? "runtime.renewAutoConnect"
                      : "runtime.generateNewCommand",
                  )}
                </Button>
              )}
            </div>
          ) : status.phase === "removed" ? (
            <p className="onboarding-status-copy">
              {t("runtime.agentConnectRemoved")}
            </p>
          ) : status.phase === "access_lost" ? (
            <p className="onboarding-status-copy">
              {t("runtime.agentConnectAccessLost")}
            </p>
          ) : (
            <>
              <div className="onboarding-status-row">
                <div className="onboarding-status-identity">
                  <Icon name="check" className="onboarding-status-icon" />
                  <strong>
                    <bdi>{agent?.name ?? agentId.slice(0, 8)}</bdi>
                  </strong>
                </div>
                {!status.canReply && (
                  <Button
                    size="sm"
                    variant="quiet"
                    icon={<Icon name="refresh" />}
                    pending={refreshing}
                    onClick={onRefresh}
                  >
                    {t("runtime.refreshStatus")}
                  </Button>
                )}
              </div>
              <div className="onboarding-status-pills">
                <Pill tone="success">{t("runtime.credentialActive")}</Pill>
                <Pill
                  tone={
                    status.presence === "online" || status.presence === "busy"
                      ? "success"
                      : "neutral"
                  }
                >
                  {codeLabel(t, status.presence ?? "offline")}
                </Pill>
                {observedLabel ? (
                  <Pill tone="neutral">
                    {status.phase === "online"
                      ? observedLabel
                      : t("runtime.lastReportedRuntime", {
                          runtime: observedLabel,
                        })}
                  </Pill>
                ) : (
                  <Pill tone="warning">{t("discussions.agentNoRuntime")}</Pill>
                )}
                {status.phase === "online" &&
                  status.runtimeSource &&
                  status.observedHarness && (
                    <Pill tone="neutral">
                      {t(runtimeSourceLabel[status.runtimeSource])}
                    </Pill>
                  )}
                {!status.dmEligible ? (
                  <Pill tone="warning">
                    {t(
                      missingReadHint
                        ? "runtime.dmUnavailableNoReadBadge"
                        : "runtime.messageDmUnavailable",
                    )}
                  </Pill>
                ) : readOnlyHint ? (
                  <Pill tone="warning">
                    {t("runtime.readOnlyNoReplyBadge")}
                  </Pill>
                ) : status.phase === "online" ? (
                  status.canReply ? (
                    <Pill tone="success">{t("discussions.agentCanReply")}</Pill>
                  ) : status.replyEligibility === "owner_read_only" ? (
                    <Pill tone="warning">
                      {t("runtime.messageOwnerReadOnly")}
                    </Pill>
                  ) : status.replyEligibility === "no_attention" ? (
                    <Pill tone="warning">
                      {t("runtime.messageNoAttention")}
                    </Pill>
                  ) : status.replyEligibility === "ineligible" ||
                    status.replyEligibility === "unknown" ? (
                    <Pill tone="warning">
                      {t("runtime.replyEligibilityBlocked")}
                    </Pill>
                  ) : null
                ) : status.replyEligibility === "owner_read_only" ? (
                  <Pill tone="warning">
                    {t("runtime.messageOwnerReadOnly")}
                  </Pill>
                ) : status.replyEligibility === "no_attention" ? (
                  <Pill tone="warning">{t("runtime.messageNoAttention")}</Pill>
                ) : status.replyEligibility === "ineligible" ? (
                  <Pill tone="warning">
                    {t("runtime.replyEligibilityBlocked")}
                  </Pill>
                ) : null}
              </div>
              <p className="onboarding-status-copy">
                {!status.dmEligible
                  ? missingReadHint
                    ? status.phase === "connected"
                      ? status.presence === "unknown"
                        ? t("runtime.agentConnectedUnknownNoRead")
                        : t("runtime.agentConnectedOfflineNoRead")
                      : t("runtime.agentConnectedOnlineNoRead")
                    : status.phase === "connected"
                      ? status.presence === "unknown"
                        ? t("runtime.agentConnectedUnknownDmUnavailable")
                        : t("runtime.agentConnectedOfflineDmUnavailable")
                      : t("runtime.agentConnectedOnlineDmUnavailable")
                  : readOnlyHint
                    ? status.phase === "connected"
                      ? status.presence === "unknown"
                        ? t("runtime.agentConnectedUnknownReadOnly")
                        : t("runtime.agentConnectedOfflineReadOnly")
                      : t("runtime.agentConnectedReadOnly")
                    : status.phase === "connected"
                      ? status.presence === "unknown"
                        ? t("runtime.agentConnectedUnknownPresence")
                        : status.replyEligibility === "eligible"
                          ? t("runtime.agentConnectedOffline")
                          : t("runtime.agentConnectedOfflineNoReply")
                      : status.canReply
                        ? t("runtime.agentConnectedCanReply")
                        : status.replyEligibility === "owner_read_only"
                          ? t("runtime.agentConnectedOwnerReadOnly")
                          : status.replyEligibility === "no_attention"
                            ? t("runtime.agentConnectedNoAttention")
                            : status.replyEligibility === "ineligible"
                              ? t("runtime.agentConnectedNotEligible")
                              : !status.runtimeReported
                                ? t("runtime.agentConnectedNoRuntime")
                                : t("runtime.agentConnectedStatusUnconfirmed")}
              </p>
              {status.phase === "connected" && (
                <RuntimeLocalGuidance mode="offline" defaultOpen />
              )}
              {status.phase === "online" && !status.runtimeReported && (
                <RuntimeLocalGuidance
                  mode={qualifyTarget ? "qualify" : "discover"}
                  harness={qualifyTarget}
                  channel={qualifyChannel}
                  defaultOpen
                />
              )}
            </>
          )}
        </section>
      )}
      {!useDialogChrome && (
        <ErrorState
          error={regenerateError ?? error}
          {...(status.phase === "access_lost" ? {} : { again: onRefresh })}
        />
      )}
      {status.connected && nextSteps}
      {!useDialogChrome &&
        (warn ? (
          <CodeCloseWarning cancel={cancelWarn} close={confirmClose} />
        ) : (
          <div className="form-actions">
            <Button variant="secondary" onClick={close}>
              {t(status.connected ? "common.done" : "runtime.closeSetup")}
            </Button>
          </div>
        ))}
    </div>
  );
}

function ConnectCodeDialog({
  path,
  agent,
  observed,
  close,
  refresh,
}: {
  path: AgentPath;
  agent: Schema<"AgentRegistration">;
  observed: Schema<"ObservedMachineRuntimeCapabilities"> | null | undefined;
  close: () => void;
  refresh: () => Promise<unknown>;
}) {
  const { t } = useLocale();
  const formId = useId();
  const detected = observed?.harnesses ?? [];
  const harnesses = availableHarnesses(detected);
  const preferred = agent.desired_runtime_config?.harness;
  const [auto, setAuto] = useState(
    Boolean(preferred && isAutoHarness(preferred)),
  );
  const [issuing, setIssuing] = useState(false);
  const [formError, setFormError] = useState<unknown>(null);
  const [reveal, setReveal] = useState<IssuedConnection>();
  const [warn, setWarn] = useState(false);
  const regenerate = useAction();
  const connection = useAgentConnectionStatus(
    reveal,
    (clearedAttempt) =>
      setReveal((current) =>
        current && current.attemptId === clearedAttempt
          ? { ...current, code: undefined }
          : current,
      ),
    refresh,
  );
  useNavigationDraft(
    connection.state.shouldWarnOnClose,
    "machine",
    "runtime.tokenCloseWarning",
  );

  useEffect(() => {
    if (!connection.state.shouldWarnOnClose && warn) setWarn(false);
  }, [connection.state.shouldWarnOnClose, warn]);

  const issueForExisting = async (
    selectedHarness: string,
    selectedChannel: string,
    autoHarness?: AutoHarness,
  ) => {
    if (autoHarness) {
      setReveal(await authorizeAutoConnect(path, agent.name, autoHarness));
      setFormError(null);
      void refresh();
      return;
    }
    const { code, agent_id, expires_at } = authorizedData(
      await api.POST(
        "/api/browser/organizations/{org}/workspaces/{workspace}/machines/{machine}/agents/{agent}/connect-code",
        { params: { path } },
      ),
    );
    setFormError(null);
    setReveal({
      attemptId: createConnectAttemptId(),
      path: { ...path, agent: agent_id },
      code,
      expiresAt: expires_at,
      harness: selectedHarness,
      channel: selectedChannel,
    });
    void refresh();
  };

  const exit = () =>
    connection.state.shouldWarnOnClose ? setWarn(true) : close();
  const connectError = regenerate.error ?? connection.error;
  const alert: ReactNode = reveal ? (
    connectError ? (
      <ErrorState
        error={connectError}
        {...(connection.state.phase === "access_lost"
          ? {}
          : { again: connection.refreshNow })}
      />
    ) : undefined
  ) : formError ? (
    <ErrorState error={formError} />
  ) : undefined;
  const footer = reveal ? (
    warn ? (
      <CodeCloseWarning cancel={() => setWarn(false)} close={close} />
    ) : connection.state.phase === "waiting" ? (
      <div className="onboarding-footer">
        <div
          className="onboarding-footer-status"
          data-state="waiting"
          role="status"
          aria-live="polite"
        >
          <span className="onboarding-dot" aria-hidden="true" />
          <span className="onboarding-footer-label">
            {t("runtime.waitingForAgentConnection")}
          </span>
          <Button
            variant="quiet"
            size="sm"
            icon={<Icon name="refresh" />}
            pending={connection.refreshing}
            onClick={connection.refreshNow}
          >
            {t("runtime.refreshStatus")}
          </Button>
        </div>
        <div className="onboarding-footer-actions">
          <Button variant="secondary" onClick={exit}>
            {t("runtime.closeSetup")}
          </Button>
        </div>
      </div>
    ) : (
      <Button variant="secondary" onClick={exit}>
        {t(connection.state.connected ? "common.done" : "runtime.closeSetup")}
      </Button>
    )
  ) : (
    <>
      <Button disabled={issuing} onClick={close}>
        {t("common.cancel")}
      </Button>
      <Button type="submit" form={formId} variant="primary" disabled={issuing}>
        {issuing
          ? t("auth.saving")
          : t(auto ? "runtime.connectAutomatically" : "runtime.generateToken")}
      </Button>
    </>
  );
  return (
    <Dialog
      title={t("runtime.connectAgent")}
      open
      close={exit}
      dismissible={!issuing && !regenerate.pending}
      kind="agent-setup"
      alert={alert}
      footer={footer}
    >
      {reveal ? (
        <ConnectionInstructions
          connection={reveal}
          status={connection.state}
          agent={connection.agent}
          error={connection.error}
          refreshing={connection.refreshing}
          regenerating={regenerate.pending}
          regenerateError={regenerate.error}
          onRefresh={connection.refreshNow}
          onRegenerate={() =>
            void regenerate.run(() =>
              issueForExisting(
                reveal.harness,
                reveal.channel,
                reveal.autoHarness,
              ),
            )
          }
          warn={warn}
          cancelWarn={() => setWarn(false)}
          confirmClose={close}
          close={exit}
          useDialogChrome
        />
      ) : (
        <OperationForm
          formId={formId}
          hideActions
          hideError
          onErrorChange={setFormError}
          label={t("runtime.generateToken")}
          onPendingChange={setIssuing}
          onSubmit={async (form) => {
            const selected = resolveSelectedRuntime(form, detected, harnesses);
            await issueForExisting(
              selected.harness,
              selected.channel,
              auto ? selectedAutoHarness(form) : undefined,
            );
            setIssuing(false);
          }}
        >
          {(locked) => (
            <>
              <ConnectionMethod
                auto={auto}
                setAuto={setAuto}
                detected={detected}
                disabled={locked}
                preferred={preferred}
              />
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

type RegisterAgentProps = {
  path: BindingPath;
  machine: string;
  workspaceName?: string | undefined;
  observed?: Schema<"MachineRegistration">["observed_runtime_capabilities"];

  close: () => void;
  refresh: () => void;
  embed?: (
    _content: ReactNode,
    _state: { close: () => void; locked: boolean },
  ) => ReactNode;
  render?: (
    _content: ReactNode,
    _footer: ReactNode,
    _alert: ReactNode,
    _state: { close: () => void; locked: boolean },
  ) => ReactNode;
  nextSteps?: (
    _agentId: string,
    _agent?: Schema<"AgentRegistration">,
  ) => ReactNode;
  onDialogState?: (_state: { close: () => void; locked: boolean }) => void;
  autoConnect?: {
    owned: boolean;
    onConversation: (_channel: string) => void;
    agentManagementHref?: (_agent: string) => string;
  };
};

export function RegisterAgent(props: RegisterAgentProps) {
  if (!props.autoConnect) return <ManualRegisterAgent {...props} />;
  return <RegisterAgentWithPicker {...props} autoConnect={props.autoConnect} />;
}

function RegisterAgentWithPicker({
  autoConnect,
  ...props
}: RegisterAgentProps & {
  autoConnect: NonNullable<RegisterAgentProps["autoConnect"]>;
}) {
  const { t } = useLocale();
  const [manual, setManual] = useState(false);
  const [locked, setLocked] = useState(false);
  useLayoutEffect(() => {
    if (!manual) props.onDialogState?.({ close: props.close, locked });
  });
  if (manual) return <ManualRegisterAgent {...props} />;
  const content = (
    <AutoConnectPicker
      path={props.path}
      detected={props.observed?.harnesses ?? []}
      owned={autoConnect.owned}
      attached
      ensureAttached={async () => {}}
      refresh={props.refresh}
      onConversation={autoConnect.onConversation}
      agentManagementHref={autoConnect.agentManagementHref}
      onLock={setLocked}
      secondary={
        <details className="onboarding-manual">
          <summary>{t("onboarding.manualTerminal")}</summary>
          <Button size="sm" disabled={locked} onClick={() => setManual(true)}>
            {t("onboarding.openTerminalSetup")}
          </Button>
        </details>
      }
    />
  );
  const footer = (
    <Button disabled={locked} onClick={props.close}>
      {t("common.done")}
    </Button>
  );
  if (props.render)
    return props.render(content, footer, null, { close: props.close, locked });
  return (
    <Dialog
      open
      title={t("agents.registerAgent")}
      close={props.close}
      dismissible={!locked}
      kind="agent-setup"
      footer={footer}
    >
      {content}
    </Dialog>
  );
}

function ManualRegisterAgent({
  path,
  machine,
  workspaceName,
  observed,

  close,
  refresh,
  embed,
  render,
  onDialogState,
  nextSteps,
}: RegisterAgentProps) {
  const { t } = useLocale();
  const formId = useId();
  const [agentId] = useState(() => crypto.randomUUID());
  const detected = observed?.harnesses ?? [];
  const harnesses = availableHarnesses(detected);
  const [reveal, setReveal] = useState<IssuedConnection>();
  const [issuing, setIssuing] = useState(false);
  const [formError, setFormError] = useState<unknown>(null);
  const [warn, setWarn] = useState(false);
  const regenerate = useAction();
  const connection = useAgentConnectionStatus(
    reveal,
    (clearedAttempt) =>
      setReveal((current) =>
        current && current.attemptId === clearedAttempt
          ? { ...current, code: undefined }
          : current,
      ),
    refresh,
  );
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
  const state = { close: exit, locked: issuing || regenerate.pending };
  useLayoutEffect(() => {
    onDialogState?.(state);
  });

  const regenerateForRegisteredAgent = async (current: IssuedConnection) => {
    const { code, agent_id, expires_at } = authorizedData(
      await api.POST(
        "/api/browser/organizations/{org}/workspaces/{workspace}/machines/{machine}/agents/{agent}/connect-code",
        { params: { path: current.path } },
      ),
    );
    setReveal({
      attemptId: createConnectAttemptId(),
      path: { ...current.path, agent: agent_id },
      code,
      expiresAt: expires_at,
      harness: current.harness,
      channel: current.channel,
      submittedPermissions: current.submittedPermissions,
    });
    refresh();
  };

  const useDialogChrome = !embed;
  const connectError = regenerate.error ?? connection.error;
  const alert: ReactNode = reveal ? (
    connectError ? (
      <ErrorState
        error={connectError}
        {...(connection.state.phase === "access_lost"
          ? {}
          : { again: connection.refreshNow })}
      />
    ) : undefined
  ) : formError ? (
    <ErrorState error={formError} />
  ) : undefined;
  const footer = reveal ? (
    warn ? (
      <CodeCloseWarning cancel={() => setWarn(false)} close={close} />
    ) : connection.state.phase === "waiting" ? (
      <div className="onboarding-footer">
        <div
          className="onboarding-footer-status"
          data-state="waiting"
          role="status"
          aria-live="polite"
        >
          <span className="onboarding-dot" aria-hidden="true" />
          <span className="onboarding-footer-label">
            {t("runtime.waitingForAgentConnection")}
          </span>
          <Button
            variant="quiet"
            size="sm"
            icon={<Icon name="refresh" />}
            pending={connection.refreshing}
            onClick={connection.refreshNow}
          >
            {t("runtime.refreshStatus")}
          </Button>
        </div>
        <div className="onboarding-footer-actions">
          <Button variant="secondary" onClick={exit}>
            {t("runtime.closeSetup")}
          </Button>
        </div>
      </div>
    ) : (
      <Button variant="secondary" onClick={exit}>
        {t(connection.state.connected ? "common.done" : "runtime.closeSetup")}
      </Button>
    )
  ) : (
    <>
      <Button disabled={issuing} onClick={exit}>
        {t("common.cancel")}
      </Button>
      <Button type="submit" form={formId} variant="primary" disabled={issuing}>
        {issuing ? t("auth.saving") : t("agents.registerAgent")}
      </Button>
    </>
  );

  const content = reveal ? (
    <ConnectionInstructions
      connection={reveal}
      status={connection.state}
      agent={connection.agent}
      error={connection.error}
      refreshing={connection.refreshing}
      regenerating={regenerate.pending}
      regenerateError={regenerate.error}
      onRefresh={connection.refreshNow}
      onRegenerate={() =>
        void regenerate.run(() => regenerateForRegisteredAgent(reveal))
      }
      warn={warn}
      cancelWarn={() => setWarn(false)}
      confirmClose={close}
      close={exit}
      nextSteps={nextSteps?.(reveal.path.agent, connection.agent)}
      useDialogChrome={useDialogChrome}
    />
  ) : (
    <>
      <p className="muted">
        {workspaceName
          ? t("runtime.registerForMachineInWorkspace", {
              machine,
              workspace: workspaceName,
            })
          : t("fleet.registerForMachine", { name: machine })}
      </p>
      {observed ? (
        <ObservedHarnesses observed={observed} />
      ) : (
        <p className="muted">{t("runtime.runtimesNotReported")}</p>
      )}
      <OperationForm
        formId={useDialogChrome ? formId : undefined}
        hideActions={useDialogChrome}
        hideError={useDialogChrome}
        onErrorChange={useDialogChrome ? setFormError : undefined}
        onPendingChange={setIssuing}
        label={t("agents.registerAgent")}
        onSubmit={async (form) => {
          const name = field(form, "name").trim();
          if (!name) throw new ValidationError("validation.agentName");
          const grantedPermissions = permissions
            .filter(({ value }) => form.getAll("permissions").includes(value))
            .map(({ value }) => value);
          const { agent_id, code, expires_at } = authorizedData(
            await api.POST(
              "/api/browser/organizations/{org}/workspaces/{workspace}/machines/{machine}/agents/connect-code",
              {
                params: { path },
                body: {
                  name,
                  agent_id: agentId,
                  permissions: grantedPermissions,
                },
              },
            ),
          );
          const selected = resolveSelectedRuntime(form, detected, harnesses);
          setFormError(null);
          setReveal({
            attemptId: createConnectAttemptId(),
            path: { ...path, agent: agent_id },
            code,
            expiresAt: expires_at,
            harness: selected.harness,
            channel: selected.channel,
            submittedPermissions: grantedPermissions,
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
            <HarnessPicker detected={detected} disabled={pending} />
            <fieldset className="scope-choices agent-permission-choices">
              <legend>{t("agents.agentPermissions")}</legend>
              <p className="muted scope-hint">
                {t("runtime.agentPermissionsHint")}
              </p>
              <div className="agent-permission-grid">
                {permissions.map(({ value, label }) => (
                  <label key={value} className="row scope-choice">
                    <Checkbox name="permissions" value={value} defaultChecked />
                    {t(label)}
                  </label>
                ))}
              </div>
            </fieldset>
          </fieldset>
        )}
      </OperationForm>
    </>
  );
  const embeddedState = {
    ...state,
    locked: issuing || regenerate.pending || !!reveal,
  };
  if (render) {
    return render(content, footer, alert, embeddedState);
  }
  return embed ? (
    embed(content, embeddedState)
  ) : (
    <Dialog
      title={t("agents.registerAgent")}
      open
      close={exit}
      dismissible={!issuing && !regenerate.pending}
      kind="agent-setup"
      alert={alert}
      footer={footer}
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
  editLane,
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
  editLane: boolean;
  floatingSaveBar?: boolean;
  includeInstructions?: boolean;
  refresh: () => Promise<unknown>;
}) {
  const { t } = useLocale();
  const [connecting, setConnecting] = useState(false);
  const [copied, setCopied] = useState(false);
  const copy = useAction();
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
        <AgentDefaultProject
          key={`project:${agent.agent_id}`}
          path={path}
          agent={agent}
          edit={edit}
          owner={editLane}
          refresh={refresh}
        />
        <AgentRuntime
          key={agent.agent_id}
          path={path}
          agent={agent}
          observedMachine={observedMachine}
          edit={edit}
          editLane={editLane}
          floatingSaveBar={floatingSaveBar}
          refresh={refresh}
        />
        <section className="stack agent-access-actions agent-danger-zone">
          <div className="row spread operation-wrap">
            <h2>{t(cleanup ? "agents.dangerZone" : "agents.agentAccess")}</h2>
            <Button
              variant="quiet"
              size="sm"
              onClick={() =>
                void copy.run(async () => {
                  await navigator.clipboard.writeText(agent.agent_id);
                  setCopied(true);
                })
              }
            >
              {t(copied ? "common.copied" : "agents.copyAgentId")}
            </Button>
          </div>
          <ErrorState error={copy.error} />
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
          agent={agent}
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
