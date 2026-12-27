import {
  defaultInstallPlatform,
  machineEnrollmentInstructions,
  machineInstallCommand,
  type InstallPlatform,
} from "../../api/runtime-commands";
import { useEffect, useRef, useState, type ReactNode } from "react";
import { useCapabilities } from "../../api/session";
import {
  Button,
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
import { useLocale } from "../../i18n/provider";
import type { WorkspaceProps } from "../Workspace";
import { AddCloudMachine } from "./AddConnection";
import { CopyAgentInstructions } from "./CopyAgentInstructions";
import {
  deriveMachineOnboardingState,
  startVisibilityPolling,
  type LocalMachineCandidate,
} from "./onboarding-state";
import type { useLocalEnrollment } from "./local-enrollment";
import { workspaceCapabilities } from "../../api/capabilities";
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

export function AddMachine(
  props: AddMachineProps & {
    initial: "local" | "cloud";
    enrollment: ReturnType<typeof useLocalEnrollment>;
    chooseWorkspace?: boolean;
  },
) {
  const { t } = useLocale();
  const kind = props.initial;
  const [cloudLocked, setCloudLocked] = useState(false);
  const render = (
    content: ReactNode,
    footer?: ReactNode,
    alert?: ReactNode,
  ) => (
    <Dialog
      title={t(
        kind === "local"
          ? "runtime.enrollMachineTitle"
          : "runtime.connectService",
      )}
      open
      close={props.close}
      dismissible={!cloudLocked}
      kind={kind === "local" ? "machine-setup" : "connection-setup"}
      alert={alert}
      footer={footer}
    >
      {content}
    </Dialog>
  );
  return kind === "cloud" ? (
    <AddCloudMachine
      {...props}
      render={render}
      changed={() => void props.refresh()}
      onLock={setCloudLocked}
    />
  ) : (
    <AddLocalMachine {...props} render={render} />
  );
}

const platformPreference = "owlspace.enrollment.platform";

function preferredPlatform(): InstallPlatform {
  try {
    const prior = localStorage.getItem(platformPreference);
    if (prior === "unix" || prior === "windows") return prior;
  } catch {
    /* Storage may be unavailable. */
  }
  const { userAgentData, platform } = navigator as Navigator & {
    userAgentData?: { platform?: string };
  };
  return defaultInstallPlatform(userAgentData?.platform || platform);
}

function LocalMachineInstructions({
  token,
  primaryCopy,
  register,
}: {
  token: string | undefined;
  primaryCopy: boolean;
  register: ReactNode;
}) {
  const { t } = useLocale();
  const [platform, setPlatform] = useState(preferredPlatform);
  const capabilities = useCapabilities(true);
  const preset = capabilities.data?.cli_install;
  const install = capabilities.data && machineInstallCommand(platform, preset);
  const instructions =
    token &&
    machineEnrollmentInstructions(location.origin, token, platform, preset);
  const language = platform === "windows" ? "PowerShell" : "Shell";
  return (
    <>
      <p className="muted onboarding-lead">{t("runtime.enrollAsAgentUser")}</p>
      <div className="onboarding-paths onboarding-paths--dual">
        <section className="onboarding-panel machine-terminal">
          <div className="onboarding-panel-head">
            <h3>{t("runtime.terminal")}</h3>
            <SegmentedControl
              label={t("runtime.targetPlatform")}
              value={platform}
              onChange={(next) => {
                setPlatform(next);
                try {
                  localStorage.setItem(platformPreference, next);
                } catch {
                  /* Continue with the selection for this dialog. */
                }
              }}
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
                  <CodeBlock code={install} language={language} wrap />
                  <p className="muted onboarding-hint">
                    {t("runtime.installAutoDaemon")}
                  </p>
                </>
              ) : capabilities.error ? (
                <ErrorState
                  error={capabilities.error}
                  again={() => void capabilities.refetch()}
                />
              ) : (
                <p className="muted onboarding-hint" role="status">
                  {t(
                    capabilities.data
                      ? "runtime.installSourceUnavailable"
                      : "common.loading",
                  )}
                </p>
              )}
            </li>
            <li>
              <div className="machine-step-head">
                <strong>{t("runtime.registerDevice")}</strong>
              </div>
              {instructions && (
                <>
                  <CodeBlock
                    code={instructions.enroll}
                    language={language}
                    wrap
                  />
                  <p className="muted onboarding-hint">
                    {t("runtime.enrollDaemonHint")} <code>owlspace daemon</code>
                  </p>
                </>
              )}
              {register}
            </li>
          </ol>
        </section>
        {instructions && capabilities.data ? (
          <CopyAgentInstructions
            prompt={instructions.agentPrompt}
            detail={t("runtime.machineAgentInstructions")}
            primary={primaryCopy}
            expanded
          />
        ) : (
          <section className="onboarding-panel agent-instructions agent-instructions--expanded agent-instructions--placeholder">
            <div className="onboarding-panel-head">
              <h3>{t("runtime.copyToAgentTitle")}</h3>
            </div>
            <p className="muted onboarding-note">
              {t("runtime.machineAgentInstructions")}
            </p>
            <div className="agent-prompt-placeholder">
              <p className="muted onboarding-hint">
                {t("runtime.agentPromptAfterRegister")}
              </p>
            </div>
          </section>
        )}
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
  enrollment,
  chooseWorkspace,
}: AddMachineProps & {
  render: (
    _content: ReactNode,
    _footer?: ReactNode,
    _alert?: ReactNode,
  ) => ReactNode;
  enrollment: ReturnType<typeof useLocalEnrollment>;
  chooseWorkspace?: boolean;
}) {
  const { t } = useLocale();
  const { issue, start } = enrollment;
  const [scope, setScope] = useState(workspace?.workspace_id ?? "");
  const selectedIssue = issue?.workspace === scope ? issue : undefined;
  const known = selectedIssue?.known;
  const issued = selectedIssue?.receipt;
  const [expiredCode, setExpiredCode] = useState<string>();
  const [refreshed, setRefreshed] = useState(false);
  const [selection, setSelection] = useState("");
  const [pollError, setPollError] = useState<unknown>();
  const update = useAction();
  const refreshRef = useRef(refresh);
  refreshRef.current = refresh;

  useEffect(() => {
    if (!issued) return;
    const timeout = setTimeout(
      () => setExpiredCode(issued.code),
      Math.max(0, Date.parse(issued.expires_at) - Date.now()),
    );
    return () => clearTimeout(timeout);
  }, [issued]);

  const onboarding = deriveMachineOnboardingState({
    tokenIssued: Boolean(issued),
    machines,
    machinesReady,
    known,
    selection,
    refreshed,
  });
  const expired = Boolean(issued && expiredCode === issued.code);
  const expiredBeforeEnrollment = expired && onboarding.phase === "waiting";
  const shouldPoll = onboarding.shouldPoll && !expiredBeforeEnrollment;
  const machine = onboarding.selected;
  const isNewlyDetected = Boolean(machine && known && !known.has(machine.id));

  useEffect(() => {
    if (!shouldPoll) return;
    return startVisibilityPolling({
      poll: () => refreshRef.current(),
      onSuccess: () => {
        setPollError(undefined);
        setRefreshed(true);
      },
      onError: setPollError,
    });
  }, [shouldPoll, issued]);

  const register = () => {
    setRefreshed(false);
    setSelection("");
    setPollError(undefined);
    start(scope, machinesReady ? machines : undefined);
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
  const activeIssue = Boolean(issued && !expiredBeforeEnrollment);
  const showDetailBanner =
    activeIssue &&
    ((onboarding.phase === "waiting" &&
      refreshed &&
      machinesReady &&
      machines.length === 0) ||
      Boolean(
        machine &&
        (onboarding.phase !== "reported" ||
          machine.attached ||
          reviewAttachment ||
          (machine.harnesses && machine.harnesses.length > 0)),
      ));

  const footer = (
    <div className="onboarding-footer">
      <div
        className="onboarding-footer-status"
        data-state={activeIssue ? onboarding.phase : undefined}
        role="status"
        aria-live="polite"
      >
        {activeIssue ? (
          onboarding.phase === "waiting" ? (
            <>
              <span className="onboarding-dot" aria-hidden="true" />
              <span className="onboarding-footer-label">
                {t(
                  fallbackSelectPrompt
                    ? "runtime.chooseEnrolledMachine"
                    : "runtime.waitingForMachine",
                )}
              </span>
              <Button
                variant="quiet"
                size="sm"
                icon={<Icon name="refresh" />}
                pending={update.pending}
                onClick={manualRefresh}
              >
                {t("runtime.refreshStatus")}
              </Button>
            </>
          ) : onboarding.phase === "ambiguous" ? (
            <>
              <span className="onboarding-dot" aria-hidden="true" />
              <span className="onboarding-footer-label">
                {t("runtime.multipleMachinesDetected", {
                  count: onboarding.detected.length,
                })}
              </span>
              <Button
                variant="quiet"
                size="sm"
                icon={<Icon name="refresh" />}
                pending={update.pending}
                onClick={manualRefresh}
              >
                {t("runtime.refreshStatus")}
              </Button>
            </>
          ) : (
            machine && (
              <>
                {onboarding.phase === "reported" ? (
                  <Icon name="check" className="onboarding-status-icon" />
                ) : (
                  <span className="onboarding-dot" aria-hidden="true" />
                )}
                <strong className="onboarding-footer-machine">
                  <bdi>{machine.name}</bdi>
                </strong>
                <code className="onboarding-short-id">
                  {machine.id.slice(0, 8)}
                </code>
                {isNewlyDetected && (
                  <Pill tone="accent">{t("runtime.newlyDetected")}</Pill>
                )}
                <Pill
                  tone={onboarding.phase === "reported" ? "success" : "warning"}
                >
                  {t(
                    onboarding.phase === "reported"
                      ? "runtime.runtimeReported"
                      : "runtime.runtimeReportPending",
                  )}
                </Pill>
                <Button
                  variant="quiet"
                  size="sm"
                  icon={<Icon name="refresh" />}
                  pending={update.pending}
                  onClick={manualRefresh}
                >
                  {t("runtime.refreshStatus")}
                </Button>
              </>
            )
          )
        ) : issue?.pending ? (
          <>
            <span className="onboarding-dot" aria-hidden="true" />
            <span className="onboarding-footer-label">
              {t("runtime.preparingRegistration")}
            </span>
          </>
        ) : expiredBeforeEnrollment ? (
          <span className="onboarding-footer-label muted">
            {t("runtime.registrationExpired")}
          </span>
        ) : null}
      </div>
      <div className="onboarding-footer-actions">
        <Button
          variant={machine && !hasNextAction ? "primary" : "secondary"}
          onClick={close}
        >
          {t(machine ? "common.done" : "runtime.closeSetup")}
        </Button>
        {activeIssue && machine && !machine.attached && reviewAttachment && (
          <Button
            variant="primary"
            onClick={() => reviewAttachment(machine.id)}
          >
            {t("fleet.attachToWorkspace")}
          </Button>
        )}
        {activeIssue && machine?.attached && addAgent && (
          <Button variant="primary" onClick={() => addAgent(machine.id)}>
            {t("runtime.addAgent")}
          </Button>
        )}
      </div>
    </div>
  );

  return render(
    <>
      <LocalMachineInstructions
        token={expired ? undefined : issued?.code}
        primaryCopy={!machine}
        register={
          <div className="stack machine-registration-controls">
            {chooseWorkspace && (
              <Field label={t("runtime.deviceWorkspace")}>
                <Combobox
                  value={scope}
                  onValueChange={setScope}
                  disabled={issue?.pending}
                >
                  <Option value="">
                    {t("runtime.deviceOrganizationOnly")}
                  </Option>
                  {org.workspaces
                    .filter(
                      (space) =>
                        workspaceCapabilities(org, space).workspaceWrite,
                    )
                    .map((space) => (
                      <Option
                        key={space.workspace_id}
                        value={space.workspace_id}
                      >
                        {space.name}
                      </Option>
                    ))}
                </Combobox>
              </Field>
            )}
            {issue?.pending ? (
              <p className="muted onboarding-hint" role="status">
                {t("runtime.preparingRegistration")}
              </p>
            ) : (
              <>
                {expiredBeforeEnrollment && (
                  <p className="muted onboarding-hint" role="status">
                    {t("runtime.registrationExpired")}
                  </p>
                )}
                {(!issued || expiredBeforeEnrollment) && (
                  <div>
                    <Button size="sm" variant="primary" onClick={register}>
                      {t(
                        issue?.receipt && !selectedIssue
                          ? "runtime.applyDeviceWorkspace"
                          : selectedIssue?.error || expiredBeforeEnrollment
                            ? "common.retry"
                            : "runtime.registerDevice",
                      )}
                    </Button>
                  </div>
                )}
              </>
            )}
          </div>
        }
      />
      {showDetailBanner && (
        <section
          className="onboarding-status"
          data-state={onboarding.phase}
          role="status"
          aria-live="polite"
        >
          {onboarding.phase === "waiting" ? (
            <p className="muted onboarding-hint">
              {t("runtime.noEnrolledMachines")} <code>owlspace doctor</code>
            </p>
          ) : (
            machine && (
              <>
                {(onboarding.phase !== "reported" ||
                  machine.attached ||
                  reviewAttachment) && (
                  <p className="onboarding-status-copy">
                    {onboarding.phase === "reported"
                      ? t(
                          machine.attached
                            ? "runtime.machineReadyDetail"
                            : "runtime.machineReadyAttachDetail",
                        )
                      : t("runtime.machineEnrolledWaitingReport")}
                  </p>
                )}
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
      )}
      {activeIssue && onboarding.showPicker && (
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
                {known && !known.has(id) && ` · ${t("runtime.newlyDetected")}`}
              </Option>
            ))}
          </Combobox>
        </Field>
      )}
    </>,
    footer,
    selectedIssue?.error || update.error || refreshError ? (
      <ErrorState
        error={selectedIssue?.error ?? update.error ?? refreshError}
      />
    ) : pollError ? (
      <ErrorState error={pollError} polite />
    ) : undefined,
  );
}
