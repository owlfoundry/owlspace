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
  Dialog,
  ErrorState,
  Icon,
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
import { useLocalEnrollment } from "./local-enrollment";
import { CompletedEnrollment } from "./CompletedEnrollment";

type AddMachineProps = Pick<WorkspaceProps, "org"> & {
  account: string;
  workspace?: WorkspaceProps["workspace"] | undefined;
  close: () => void;
  refresh: () => Promise<unknown>;
  refreshError?: unknown;
  machines: readonly LocalMachineCandidate[];
  agentManagementHref?: (
    _agent: string,
    _workspace: WorkspaceProps["workspace"],
  ) => string;
  openConversation?: (
    _channel: string,
    _workspace: WorkspaceProps["workspace"],
  ) => void;
};

export function AddMachine(
  props: AddMachineProps & {
    initial: "local" | "cloud";
  },
) {
  const { t } = useLocale();
  const kind = props.initial;
  const [cloudLocked, setCloudLocked] = useState(false);
  const render = (
    content: ReactNode,
    footer?: ReactNode,
    alert?: ReactNode,
    state?: { close: () => void; locked: boolean },
  ) => (
    <Dialog
      title={t(
        kind === "local"
          ? "runtime.enrollMachineTitle"
          : "runtime.connectService",
      )}
      open
      close={state?.close ?? props.close}
      dismissible={!cloudLocked && !state?.locked}
      kind={kind === "local" ? "machine-setup" : "connection-setup"}
      alert={alert}
      footer={footer}
    >
      {content}
    </Dialog>
  );
  return kind === "cloud" ? (
    <AddCloudMachine
      org={props.org}
      workspace={props.workspace}
      close={props.close}
      render={render}
      changed={() => void props.refresh()}
      onLock={setCloudLocked}
    />
  ) : (
    <AddLocalMachine
      key={`${props.account}:${props.org.organization_id}`}
      {...props}
      render={render}
    />
  );
}

const platformPreference = "owlspace.enrollment.platform";

function preferredPlatform(): InstallPlatform {
  try {
    const prior = localStorage.getItem(platformPreference);
    if (prior === "unix" || prior === "windows" || prior === "cmd")
      return prior;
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
  const language =
    platform === "cmd"
      ? "CMD"
      : platform === "windows"
        ? "PowerShell"
        : "Shell";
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
                { value: "windows", label: t("runtime.platformPowerShell") },
                { value: "cmd", label: t("runtime.platformCmd") },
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
  account,
  org,
  workspace,
  close,
  refresh,
  refreshError,
  machines,
  openConversation,
  agentManagementHref,
  render,
}: AddMachineProps & {
  render: (
    _content: ReactNode,
    _footer?: ReactNode,
    _alert?: ReactNode,
    _state?: { close: () => void; locked: boolean },
  ) => ReactNode;
}) {
  const { t } = useLocale();
  const { issue, start, checkReceipt, markExpired } = useLocalEnrollment(
    account,
    org.organization_id,
  );
  const { setupId, expiresAt, receiptStatus, redeemedMachineId } = issue ?? {};
  useEffect(() => {
    if (issue) return;
    // Skip StrictMode's first effect setup, which is immediately cleaned up.
    let cancelled = false;
    queueMicrotask(() => {
      if (!cancelled) start();
    });
    return () => {
      cancelled = true;
    };
  }, [issue, start]);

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
    start();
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

  const activeToken = onboarding.phase === "waiting" ? issue?.code : undefined;
  const isRedeemed = Boolean(redeemedMachineId);
  const alert =
    issue?.error || update.error || refreshError ? (
      <ErrorState error={issue?.error ?? update.error ?? refreshError} />
    ) : pollError ? (
      <ErrorState error={pollError} polite />
    ) : undefined;
  if (onboarding.phase === "reported" && machine) {
    return (
      <CompletedEnrollment
        key={machine.id}
        {...{
          org,
          workspace,
          machine,
          close,
          refresh,
          render,
          openConversation,
          agentManagementHref,
          alert,
        }}
        commands={
          <LocalMachineInstructions
            token={undefined}
            primaryCopy={false}
            register={null}
          />
        }
      />
    );
  }
  const showDetailBanner =
    onboarding.phase === "enrolled" || onboarding.phase === "revoked";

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
        ) : onboarding.phase === "revoked" && machine ? (
          <>
            <strong className="onboarding-footer-machine">
              <bdi>{machine.name}</bdi>
            </strong>
            <Pill tone="warning">{t("cloud.revoked")}</Pill>
          </>
        ) : null}
      </div>
      <div className="onboarding-footer-actions">
        <Button variant={isRedeemed ? "primary" : "secondary"} onClick={close}>
          {t(isRedeemed ? "common.done" : "runtime.closeSetup")}
        </Button>
      </div>
    </div>
  );

  return render(
    <>
      {!isRedeemed && (
        <LocalMachineInstructions
          token={activeToken}
          primaryCopy
          register={
            <div className="stack machine-registration-controls">
              {!issue || issue.pending ? (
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
                        {t("common.retry")}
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
          data-state={onboarding.phase}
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
          ) : (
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
          )}
        </section>
      )}
    </>,
    footer,
    alert,
  );
}
