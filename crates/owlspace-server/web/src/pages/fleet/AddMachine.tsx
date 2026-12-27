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
import { RuntimeLocalGuidance, runtimeName } from "./Runtime";

type AddMachineProps = Pick<WorkspaceProps, "org"> & {
  workspace?: WorkspaceProps["workspace"] | undefined;
  close: () => void;
  refresh: () => Promise<unknown>;
  refreshError?: unknown;
  machinesReady?: boolean;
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
  const { issue, start, reset, checkReceipt, markExpired } = enrollment;
  const [scope, setScope] = useState(workspace?.workspace_id ?? "");
  const [scopeChangedAfterIssue, setScopeChangedAfterIssue] = useState(false);
  const selectedIssue = issue?.workspace === scope ? issue : undefined;
  const setupId = selectedIssue?.setupId;
  const expiresAt = selectedIssue?.expiresAt;
  const receiptStatus = selectedIssue?.receiptStatus;
  const redeemedMachineId = selectedIssue?.redeemedMachineId;

  const [pollError, setPollError] = useState<unknown>();
  const update = useAction();
  const refreshRef = useRef(refresh);
  refreshRef.current = refresh;
  const checkReceiptRef = useRef(checkReceipt);
  checkReceiptRef.current = checkReceipt;
  const markExpiredRef = useRef(markExpired);
  markExpiredRef.current = markExpired;

  const alreadyExpired =
    receiptStatus === "pending" &&
    Boolean(expiresAt && Date.parse(expiresAt) <= Date.now());

  // Expire only while waiting for redemption; a redeemed enrollment stays valid.
  useEffect(() => {
    if (!setupId || !expiresAt || receiptStatus !== "pending") return;
    const delayMs = Math.max(0, Date.parse(expiresAt) - Date.now());
    if (delayMs === 0) {
      markExpiredRef.current(setupId);
      return;
    }
    const timeout = setTimeout(() => {
      markExpiredRef.current(setupId);
    }, delayMs);
    return () => clearTimeout(timeout);
  }, [setupId, expiresAt, receiptStatus]);

  const onboarding = deriveMachineOnboardingState({
    setupId,
    receiptStatus: alreadyExpired ? "expired" : receiptStatus,
    redeemedMachineId,
    machines,
  });
  const machine = onboarding.machine;
  const targetWorkspaceName = scope
    ? (org.workspaces.find((space) => space.workspace_id === scope)?.name ??
      workspace?.name)
    : undefined;

  useEffect(() => {
    if (!onboarding.shouldPollReceipt || !setupId) return;
    return startVisibilityPolling({
      poll: async () => {
        const result = await checkReceiptRef.current();
        if (result.redeemedMachineId) {
          await refreshRef.current();
        }
      },
      onSuccess: () => setPollError(undefined),
      onError: setPollError,
    });
  }, [onboarding.shouldPollReceipt, setupId]);

  useEffect(() => {
    if (!onboarding.shouldPollMachines || !redeemedMachineId) return;
    return startVisibilityPolling({
      poll: () => refreshRef.current(),
      onSuccess: () => setPollError(undefined),
      onError: setPollError,
    });
  }, [onboarding.shouldPollMachines, redeemedMachineId]);

  const register = () => {
    setPollError(undefined);
    setScopeChangedAfterIssue(false);
    start(scope);
  };

  const manualRefresh = () => {
    setPollError(undefined);
    void update.run(async () => {
      if (onboarding.shouldPollReceipt) {
        const result = await checkReceipt();
        if (result.redeemedMachineId) {
          await refresh();
        }
      } else {
        await refresh();
      }
    });
  };

  const activeToken =
    onboarding.phase === "waiting" ? selectedIssue?.code : undefined;
  const isRedeemed = Boolean(redeemedMachineId);
  const hasNextAction = Boolean(
    machine &&
    machine.credentialActive &&
    ((machine.attached && addAgent) || (!machine.attached && reviewAttachment)),
  );
  const showDetailBanner =
    onboarding.phase === "enrolled" ||
    onboarding.phase === "reported" ||
    onboarding.phase === "revoked";

  const footer = (
    <div className="onboarding-footer">
      <div
        className="onboarding-footer-status"
        data-state={onboarding.phase !== "idle" ? onboarding.phase : undefined}
        role="status"
        aria-live="polite"
      >
        {onboarding.phase === "waiting" ? (
          <>
            <span className="onboarding-dot" aria-hidden="true" />
            <span className="onboarding-footer-label">
              {t("runtime.waitingForMachine")}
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
        ) : onboarding.phase === "enrolled" ? (
          <>
            <span className="onboarding-dot" aria-hidden="true" />
            {machine ? (
              <>
                <strong className="onboarding-footer-machine">
                  <bdi>{machine.name}</bdi>
                </strong>
                <code className="onboarding-short-id">
                  {machine.id.slice(0, 8)}
                </code>
                <Pill tone="warning">{t("runtime.runtimeReportPending")}</Pill>
              </>
            ) : (
              <span className="onboarding-footer-label">
                {t("runtime.deviceEnrolledLoading")}
              </span>
            )}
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
        ) : onboarding.phase === "reported" && machine ? (
          <>
            <Icon name="check" className="onboarding-status-icon" />
            <strong className="onboarding-footer-machine">
              <bdi>{machine.name}</bdi>
            </strong>
            <code className="onboarding-short-id">
              {machine.id.slice(0, 8)}
            </code>
            <Pill
              tone={
                onboarding.runtimeDiagnosis === "verified"
                  ? "success"
                  : "warning"
              }
            >
              {t(
                onboarding.runtimeDiagnosis === "verified"
                  ? "runtime.runtimeReported"
                  : onboarding.runtimeDiagnosis === "empty"
                    ? "runtime.reportReceivedNoRuntimes"
                    : onboarding.runtimeDiagnosis === "unverified_only"
                      ? "runtime.reportReceivedUnverified"
                      : "runtime.runtimeReportedPartial",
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
        ) : onboarding.phase === "revoked" && machine ? (
          <>
            <strong className="onboarding-footer-machine">
              <bdi>{machine.name}</bdi>
            </strong>
            <Pill tone="warning">{t("cloud.revoked")}</Pill>
          </>
        ) : selectedIssue?.pending ? (
          <>
            <span className="onboarding-dot" aria-hidden="true" />
            <span className="onboarding-footer-label">
              {t("runtime.preparingRegistration")}
            </span>
          </>
        ) : null}
      </div>
      <div className="onboarding-footer-actions">
        <Button
          variant={isRedeemed && !hasNextAction ? "primary" : "secondary"}
          onClick={close}
        >
          {t(isRedeemed ? "common.done" : "runtime.closeSetup")}
        </Button>
        {machine &&
          machine.credentialActive &&
          !machine.attached &&
          reviewAttachment && (
            <Button
              variant="primary"
              onClick={() => reviewAttachment(machine.id)}
            >
              {t("fleet.attachToWorkspace")}
            </Button>
          )}
        {machine &&
          machine.credentialActive &&
          machine.attached &&
          addAgent && (
            <Button variant="primary" onClick={() => addAgent(machine.id)}>
              {t("runtime.addAgent")}
            </Button>
          )}
      </div>
    </div>
  );

  const workspaceScopePicker = chooseWorkspace ? (
    <Field label={t("runtime.deviceWorkspace")}>
      <Combobox
        value={scope}
        onValueChange={(next) => {
          if (next === scope) return;
          if (issue) setScopeChangedAfterIssue(true);
          reset();
          setScope(next);
          setPollError(undefined);
        }}
      >
        <Option value="">{t("runtime.deviceOrganizationOnly")}</Option>
        {org.workspaces
          .filter((space) => workspaceCapabilities(org, space).workspaceWrite)
          .map((space) => (
            <Option key={space.workspace_id} value={space.workspace_id}>
              {space.name}
            </Option>
          ))}
      </Combobox>
    </Field>
  ) : null;

  return render(
    <>
      {!isRedeemed && (
        <LocalMachineInstructions
          token={activeToken}
          primaryCopy
          register={
            <div className="stack machine-registration-controls">
              {workspaceScopePicker}
              {selectedIssue?.pending ? (
                <p className="muted onboarding-hint" role="status">
                  {t("runtime.preparingRegistration")}
                </p>
              ) : (
                <>
                  {onboarding.phase === "expired" && (
                    <p className="muted onboarding-hint" role="status">
                      {t("runtime.registrationExpired")}
                    </p>
                  )}
                  {onboarding.phase === "unavailable" && (
                    <p className="muted onboarding-hint" role="status">
                      {t("runtime.registrationUnavailable")}
                    </p>
                  )}
                  {onboarding.canRetryIssue && (
                    <div>
                      <Button size="sm" variant="primary" onClick={register}>
                        {t(
                          scopeChangedAfterIssue && !selectedIssue
                            ? "runtime.applyDeviceWorkspace"
                            : selectedIssue?.error ||
                                onboarding.phase === "expired" ||
                                onboarding.phase === "unavailable" ||
                                onboarding.phase === "revoked"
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
      )}
      {showDetailBanner && (
        <section
          className="onboarding-status"
          data-state={
            onboarding.phase === "reported" &&
            onboarding.runtimeDiagnosis !== "verified"
              ? "warning"
              : onboarding.phase
          }
          role="status"
          aria-live="polite"
        >
          {onboarding.phase === "revoked" ? (
            <>
              <p className="onboarding-status-copy">
                {t("runtime.deviceRevokedDetail")}
              </p>
              <div>
                <Button size="sm" variant="primary" onClick={register}>
                  {t("common.retry")}
                </Button>
              </div>
            </>
          ) : onboarding.phase === "enrolled" ? (
            <>
              <p className="onboarding-status-copy">
                {machine
                  ? t("runtime.machineEnrolledWaitingReport")
                  : t("runtime.deviceEnrolledLoading")}
              </p>
              <p className="muted onboarding-hint">
                {t("runtime.machineDaemonFallbackHint")}
              </p>
            </>
          ) : (
            machine && (
              <>
                <div className="onboarding-status-row">
                  <div className="onboarding-status-identity">
                    <Icon name="check" className="onboarding-status-icon" />
                    <strong>
                      <bdi>{machine.name}</bdi>
                    </strong>
                    <code className="onboarding-short-id">
                      {machine.id.slice(0, 8)}
                    </code>
                  </div>
                  {targetWorkspaceName ? (
                    <Pill tone={machine.attached ? "success" : "warning"}>
                      {t(
                        machine.attached
                          ? "runtime.attachedWorkspaceBadge"
                          : "runtime.notAttachedWorkspaceBadge",
                        { workspace: targetWorkspaceName },
                      )}
                    </Pill>
                  ) : (
                    <Pill tone="warning">
                      {t("runtime.orgOnlyUnattachedBadge")}
                    </Pill>
                  )}
                </div>
                <p className="onboarding-status-copy">
                  {!machine.attached
                    ? reviewAttachment
                      ? t(
                          targetWorkspaceName
                            ? "runtime.machineReadyAttachDetail"
                            : "runtime.machineOrgOnlyAttachDetail",
                        )
                      : t("runtime.machineOrgOnlyNoWriteDetail")
                    : onboarding.runtimeDiagnosis === "empty"
                      ? t("runtime.machineReadyEmptyRuntimes")
                      : onboarding.runtimeDiagnosis === "unverified_only"
                        ? t("runtime.machineReadyUnverifiedRuntimes")
                        : t("runtime.machineReadyDetail")}
                </p>
                {machine.runtimes && machine.runtimes.length > 0 ? (
                  <ul className="runtime-list">
                    {machine.runtimes.map((runtime) => (
                      <li className="row operation-wrap" key={runtime.harness}>
                        <strong>{runtimeName(runtime.harness)}</strong>
                        {runtime.version && <code>{runtime.version}</code>}
                        {runtime.availableChannels.length > 0 ? (
                          runtime.availableChannels.map((channel) => (
                            <Pill key={channel} tone="success">
                              {channel}
                            </Pill>
                          ))
                        ) : (
                          <Pill tone="warning">
                            {t("runtime.noVerifiedChannels")}
                          </Pill>
                        )}
                      </li>
                    ))}
                  </ul>
                ) : null}
                {onboarding.runtimeDiagnosis === "empty" && (
                  <RuntimeLocalGuidance mode="discover" defaultOpen />
                )}
                {(onboarding.runtimeDiagnosis === "unverified_only" ||
                  onboarding.runtimeDiagnosis === "partial_verified") && (
                  <RuntimeLocalGuidance
                    mode="qualify"
                    harness={onboarding.unverifiedHarnesses[0]}
                    defaultOpen={
                      onboarding.runtimeDiagnosis === "unverified_only"
                    }
                  />
                )}
              </>
            )
          )}
        </section>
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
