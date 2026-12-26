import {
  defaultInstallPlatform,
  machineEnrollmentInstructions,
  type InstallPlatform,
} from "../../api/runtime-commands";
import { useEffect, useRef, useState, type ReactNode } from "react";
import { api, required, useCapabilities } from "../../api/session";
import {
  Button,
  Checkbox,
  CodeBlock,
  Combobox,
  Dialog,
  ErrorState,
  Field,
  Icon,
  Option,
  Pill,
  SegmentedControl,
} from "../../components/ui";
import { useAction } from "../../components/ui/action";
import { OperationForm } from "../../components/ui/Operations";
import { useLocale } from "../../i18n/provider";
import type { WorkspaceProps } from "../Workspace";
import { AddCloudMachine } from "./AddConnection";
import { CopyAgentInstructions } from "./CopyAgentInstructions";
import {
  deriveMachineOnboardingState,
  startVisibilityPolling,
  type LocalMachineCandidate,
} from "./onboarding-state";
import { runtimeName } from "./Runtime";

type AddMachineProps = Pick<WorkspaceProps, "org"> & {
  workspace?: WorkspaceProps["workspace"] | undefined;
  close: () => void;
  refresh: () => Promise<unknown>;
  refreshError?: unknown;
  machinesReady: boolean;
  machines: readonly LocalMachineCandidate[];
  addAgent?: (_id: string) => void;
  reviewAttachment?: (_id: string) => void;
};

type SetupState = { close: () => void; pending: boolean; issued: boolean };

export function AddMachine(
  props: AddMachineProps & { initial: "local" | "cloud" },
) {
  const { t } = useLocale();
  const kind = props.initial;
  const [cloudLocked, setCloudLocked] = useState(false);
  const render = (content: ReactNode, state: SetupState) => (
    <Dialog
      title={t(
        kind === "local"
          ? "runtime.enrollMachineTitle"
          : "runtime.connectService",
      )}
      open
      close={state.close}
      dismissible={!state.pending}
      kind="machine-setup"
    >
      {content}
    </Dialog>
  );
  return kind === "cloud" ? (
    render(
      <AddCloudMachine
        {...props}
        changed={() => void props.refresh()}
        onLock={setCloudLocked}
      />,
      { close: props.close, pending: cloudLocked, issued: false },
    )
  ) : (
    <AddLocalMachine {...props} render={render} />
  );
}

function LocalMachineInstructions({
  origin,
  token,
  primaryCopy,
}: {
  origin: string;
  token: string;
  primaryCopy: boolean;
}) {
  const { t } = useLocale();
  const [platform, setPlatform] = useState<InstallPlatform>(() =>
    defaultInstallPlatform(navigator.platform),
  );
  const capabilities = useCapabilities(true);
  if (!capabilities.data) {
    return capabilities.error ? (
      <ErrorState
        error={capabilities.error}
        again={() => void capabilities.refetch()}
      />
    ) : (
      <p className="muted" role="status">
        {t("common.loading")}
      </p>
    );
  }
  const { install, enroll, agentPrompt } = machineEnrollmentInstructions(
    origin,
    token,
    platform,
    capabilities.data.cli_install,
  );
  return (
    <>
      <p className="muted onboarding-lead">{t("runtime.enrollAsAgentUser")}</p>
      <div className="onboarding-paths">
        <section className="onboarding-panel machine-terminal">
          <div className="onboarding-panel-head">
            <h3>{t("runtime.terminal")}</h3>
            <SegmentedControl
              label={t("runtime.targetPlatform")}
              value={platform}
              onChange={setPlatform}
              options={[
                { value: "unix", label: t("runtime.platformUnix") },
                { value: "windows", label: t("runtime.platformWindows") },
              ]}
            />
          </div>
          <ol className="machine-terminal-steps">
            <li>
              <div className="machine-step-head">
                <strong>{t("runtime.installCli")}</strong>
                <span className="muted">{t("runtime.ifNotInstalled")}</span>
              </div>
              {install ? (
                <>
                  <CodeBlock code={install} />
                  <p className="muted onboarding-hint">
                    {t("runtime.installAutoDaemon")}
                  </p>
                </>
              ) : (
                <p className="muted onboarding-hint">
                  {t("runtime.installSourceUnavailable")}
                </p>
              )}
            </li>
            <li>
              <div className="machine-step-head">
                <strong>{t("runtime.enrollMachine")}</strong>
              </div>
              <CodeBlock code={enroll} singleLine />
              <p className="muted onboarding-hint">
                {t("runtime.enrollDaemonHint")} <code>owlspace daemon</code>
              </p>
            </li>
          </ol>
        </section>
        <CopyAgentInstructions
          prompt={agentPrompt}
          detail={t("runtime.machineAgentInstructions")}
          primary={primaryCopy}
        />
      </div>
    </>
  );
}

function AddLocalMachine({
  org,
  workspace,
  close,
  refresh,
  refreshError,
  machines,
  machinesReady,
  addAgent,
  reviewAttachment,
  render,
}: AddMachineProps & {
  render: (_content: ReactNode, _state: SetupState) => ReactNode;
}) {
  const { t } = useLocale();
  const [token, setToken] = useState<string>();
  const [pending, setPending] = useState(false);
  const [exit, setExit] = useState<() => void>();
  const [refreshed, setRefreshed] = useState(false);
  const [known, setKnown] = useState<ReadonlySet<string>>();
  const [selection, setSelection] = useState("");
  const [pollError, setPollError] = useState<unknown>();
  const update = useAction();

  const refreshRef = useRef(refresh);
  refreshRef.current = refresh;

  const onboarding = deriveMachineOnboardingState({
    tokenIssued: Boolean(token),
    machines,
    machinesReady,
    known,
    selection,
    refreshed,
  });
  const machine = onboarding.selected;
  const isNewlyDetected = Boolean(machine && known && !known.has(machine.id));

  useEffect(() => {
    if (!onboarding.shouldPoll) return;
    return startVisibilityPolling({
      poll: () => refreshRef.current(),
      onSuccess: () => {
        setPollError(undefined);
        setRefreshed(true);
      },
      onError: setPollError,
    });
  }, [onboarding.shouldPoll]);

  const proceed = (next: () => void) => {
    if (onboarding.shouldWarnOnProceed) setExit(() => next);
    else next();
  };
  const requestClose = () => {
    if (onboarding.shouldWarnOnClose) setExit(() => close);
    else close();
  };
  const manualRefresh = () => {
    setPollError(undefined);
    void update.run(async () => {
      await refresh();
      setRefreshed(true);
    });
  };
  const pickerOptions =
    onboarding.detected.length > 1 ? onboarding.detected : machines;
  const hasNextAction = Boolean(
    machine &&
    ((machine.attached && addAgent) || (!machine.attached && reviewAttachment)),
  );
  const fallbackSelectPrompt =
    !known && refreshed && machinesReady && machines.length > 0;

  return render(
    <>
      {token ? (
        <div className="stack">
          <LocalMachineInstructions
            origin={location.origin}
            token={token}
            primaryCopy={!machine}
          />
          <section
            className="onboarding-status"
            data-state={onboarding.phase}
            role="status"
            aria-live="polite"
          >
            {onboarding.phase === "waiting" ? (
              <div className="onboarding-status-row">
                <div className="onboarding-status-copy-group">
                  <span className="onboarding-dot" aria-hidden="true" />
                  <div className="onboarding-status-text">
                    <strong>
                      {t(
                        fallbackSelectPrompt
                          ? "runtime.chooseEnrolledMachine"
                          : "runtime.waitingForMachine",
                      )}
                    </strong>
                    {refreshed && machinesReady && machines.length === 0 && (
                      <p className="muted onboarding-hint">
                        {t("runtime.noEnrolledMachines")}{" "}
                        <code>owlspace doctor</code>
                      </p>
                    )}
                  </div>
                </div>
                <Button
                  size="sm"
                  pending={update.pending}
                  onClick={manualRefresh}
                >
                  {t("runtime.refreshStatus")}
                </Button>
              </div>
            ) : onboarding.phase === "ambiguous" ? (
              <div className="onboarding-status-copy-group">
                <span className="onboarding-dot" aria-hidden="true" />
                <div className="onboarding-status-text">
                  <strong>
                    {t("runtime.multipleMachinesDetected", {
                      count: onboarding.detected.length,
                    })}
                  </strong>
                </div>
              </div>
            ) : (
              machine && (
                <>
                  <div className="onboarding-status-identity">
                    {onboarding.phase === "reported" ? (
                      <Icon name="check" className="onboarding-status-icon" />
                    ) : (
                      <span className="onboarding-dot" aria-hidden="true" />
                    )}
                    <strong>
                      <bdi>{machine.name}</bdi>
                    </strong>
                    <code className="onboarding-short-id">
                      {machine.id.slice(0, 8)}
                    </code>
                    {isNewlyDetected && (
                      <Pill tone="accent">{t("runtime.newlyDetected")}</Pill>
                    )}
                    <Pill
                      tone={
                        onboarding.phase === "reported" ? "success" : "warning"
                      }
                    >
                      {t(
                        onboarding.phase === "reported"
                          ? "runtime.runtimeReported"
                          : "runtime.runtimeReportPending",
                      )}
                    </Pill>
                  </div>
                  <p className="onboarding-status-copy">
                    {onboarding.phase === "reported"
                      ? t(
                          machine.attached
                            ? "runtime.machineReadyDetail"
                            : "runtime.machineReadyAttachDetail",
                        )
                      : t("runtime.machineEnrolledWaitingReport")}
                  </p>
                  {onboarding.phase === "enrolled" && (
                    <p className="muted onboarding-hint">
                      {t("runtime.machineDaemonFallbackHint")}
                    </p>
                  )}
                  {onboarding.phase === "reported" &&
                    machine.harnesses &&
                    machine.harnesses.length > 0 && (
                      <p className="muted onboarding-hint">
                        {t("runtime.detectedRuntimes")}:{" "}
                        {machine.harnesses.map(runtimeName).join(", ")}
                      </p>
                    )}
                </>
              )
            )}
          </section>
          {onboarding.showPicker && (
            <Field label={t("runtime.pickMachine")}>
              <Combobox
                value={machine?.id ?? selection}
                onValueChange={setSelection}
                disabled={update.pending}
              >
                <Option value="">{t("runtime.chooseMachineLabel")}</Option>
                {pickerOptions.map(({ id, name, attached }) => (
                  <Option
                    key={id}
                    value={id}
                    description={`${id.slice(0, 8)}${attached ? ` · ${t("runtime.workspaceAttached")}` : ""}`}
                  >
                    {name}
                    {known &&
                      !known.has(id) &&
                      ` · ${t("runtime.newlyDetected")}`}
                  </Option>
                ))}
              </Combobox>
            </Field>
          )}
          <ErrorState error={update.error ?? pollError ?? refreshError} />
          {exit && (
            <p className="callout" role="alert">
              {t("runtime.tokenCloseWarning")}
            </p>
          )}
          <div className="form-actions">
            {exit ? (
              <>
                <Button onClick={() => setExit(undefined)}>
                  {t("common.cancel")}
                </Button>
                <Button variant="danger" onClick={exit}>
                  {t("common.close")}
                </Button>
              </>
            ) : (
              <>
                {onboarding.phase !== "waiting" && (
                  <Button
                    variant="quiet"
                    className="onboarding-action-leading"
                    pending={update.pending}
                    onClick={manualRefresh}
                  >
                    {t("runtime.refreshStatus")}
                  </Button>
                )}
                <Button
                  variant={
                    machine
                      ? hasNextAction
                        ? "quiet"
                        : "primary"
                      : "secondary"
                  }
                  onClick={requestClose}
                >
                  {t("common.done")}
                </Button>
                {machine && !machine.attached && reviewAttachment && (
                  <Button
                    variant="primary"
                    onClick={() => proceed(() => reviewAttachment(machine.id))}
                  >
                    {t("fleet.attachToWorkspace")}
                  </Button>
                )}
                {machine?.attached && addAgent && (
                  <Button
                    variant="primary"
                    onClick={() => proceed(() => addAgent(machine.id))}
                  >
                    {t("runtime.addAgent")}
                  </Button>
                )}
              </>
            )}
          </div>
        </div>
      ) : (
        <OperationForm
          label={t("runtime.generateToken")}
          onPendingChange={setPending}
          alternative={(locked) => (
            <Button disabled={locked} onClick={close}>
              {t("common.cancel")}
            </Button>
          )}
          onSubmit={async (form) => {
            const result = required(
              await api.POST(
                "/api/browser/organizations/{org}/machine-enrollments",
                {
                  params: { path: { org: org.organization_id } },
                  body: {
                    kind: "local_daemon",
                    workspace_ids:
                      workspace && form.has("attach")
                        ? [workspace.workspace_id]
                        : [],
                  },
                },
              ),
            );
            setPending(false);
            if (machinesReady) setKnown(new Set(machines.map(({ id }) => id)));
            setToken(result.code);
          }}
        >
          {(locked) => (
            <>
              <p>{t("runtime.enrollAsAgentUser")}</p>
              {workspace && (
                <label className="row scope-choice">
                  <Checkbox name="attach" disabled={locked} defaultChecked />
                  {t("fleet.attachOnEnroll", { workspace: workspace.name })}
                </label>
              )}
            </>
          )}
        </OperationForm>
      )}
    </>,
    {
      close: requestClose,
      pending: pending || update.pending,
      issued: !!token,
    },
  );
}
