import {
  defaultInstallPlatform,
  machineEnrollmentInstructions,
  machineInstallCommand,
  type InstallPlatform,
} from "../../api/runtime-commands";
import { useEffect, useId, useRef, useState, type ReactNode } from "react";
import { useQueries } from "@tanstack/react-query";
import { api, ensureOk, useCapabilities } from "../../api/session";
import { attachMachine } from "../../api/cloud";
import { workspaceMachineOptions } from "../../api/projects";
import { readable } from "../../api/workspace";
import {
  Button,
  Checkbox,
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
import { workspaceCapabilities } from "../../api/capabilities";
import { RuntimeLocalGuidance, runtimeName } from "./Runtime";

type AddMachineProps = Pick<WorkspaceProps, "org"> & {
  account: string;
  workspace?: WorkspaceProps["workspace"] | undefined;
  close: () => void;
  refresh: () => Promise<unknown>;
  refreshError?: unknown;
  machines: readonly LocalMachineCandidate[];
  addAgent?: (_id: string, _workspace: WorkspaceProps["workspace"]) => void;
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
  addAgent,
  render,
}: AddMachineProps & {
  render: (
    _content: ReactNode,
    _footer?: ReactNode,
    _alert?: ReactNode,
  ) => ReactNode;
}) {
  const { t } = useLocale();
  const { issue, start, checkReceipt, markExpired } = useLocalEnrollment(
    account,
    org.organization_id,
  );
  const { setupId, expiresAt, receiptStatus, redeemedMachineId } = issue ?? {};
  const preferredWorkspaceId = workspace?.workspace_id;
  const [selectedWorkspaceIds, setSelectedWorkspaceIds] = useState(() =>
    preferredWorkspaceId ? [preferredWorkspaceId] : [],
  );
  const workspacesHeading = useId();
  const attachment = useAction();
  const [savedAttachments, setSavedAttachments] = useState(false);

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
  const activeMachine = machine?.credentialActive ? machine : undefined;
  const writable = org.workspaces.filter(
    (space) => workspaceCapabilities(org, space).workspaceWrite,
  );
  // Org machine summaries only show explicit memberships to regular members.
  // Default-write workspaces can also admit attachment without membership.
  const implicit =
    activeMachine && org.role === "member"
      ? writable.filter(
          (space) =>
            space.default_access === "write" &&
            !activeMachine.workspaceIds.includes(space.workspace_id),
        )
      : [];
  const projections = useQueries({
    queries: implicit.map((space) =>
      workspaceMachineOptions({
        org: org.organization_id,
        workspace: space.workspace_id,
      }),
    ),
  });
  const isAttached = (id: string) => {
    if (!activeMachine) return false;
    if (activeMachine.workspaceIds.includes(id)) return true;
    const query =
      projections[implicit.findIndex((space) => space.workspace_id === id)];
    return (
      !!query &&
      !!readable(query)?.some((row) => row.machine_id === activeMachine.id)
    );
  };
  const attached = writable.filter((space) => isAttached(space.workspace_id));
  const toAttach = activeMachine
    ? writable.filter(
        (space) =>
          !isAttached(space.workspace_id) &&
          selectedWorkspaceIds.includes(space.workspace_id),
      )
    : [];
  const agentWorkspace =
    attached.find((space) => space.workspace_id === preferredWorkspaceId) ??
    attached[0];

  const attachSelected = () => {
    if (!activeMachine || toAttach.length === 0) return;
    void attachment.run(async () => {
      setSavedAttachments(false);
      const saved = new Set<string>();
      try {
        for (const space of toAttach) {
          const { response } = await api.PUT(attachMachine, {
            params: {
              path: {
                org: org.organization_id,
                workspace: space.workspace_id,
                machine: activeMachine.id,
              },
            },
          });
          ensureOk(response);
          saved.add(space.workspace_id);
        }
      } finally {
        // A multi-workspace save can succeed in part. Keep those attachments
        // visible and preserve the selections that still need saving.
        await refresh();
        setSelectedWorkspaceIds((current) =>
          current.filter((id) => !saved.has(id)),
        );
      }
      setSavedAttachments(true);
    });
  };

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
    attachment.clear();
    setSavedAttachments(false);
    setSelectedWorkspaceIds(preferredWorkspaceId ? [preferredWorkspaceId] : []);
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
  const showAttachment = !!activeMachine && writable.length > 0;
  const canAddAgent = !!(activeMachine && agentWorkspace && addAgent);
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
        ) : onboarding.phase === "reported" ? (
          <>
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
        ) : null}
      </div>
      <div className="onboarding-footer-actions">
        <Button
          variant={
            isRedeemed && toAttach.length === 0 && !canAddAgent
              ? "primary"
              : "secondary"
          }
          disabled={attachment.pending}
          onClick={close}
        >
          {t(isRedeemed ? "common.done" : "runtime.closeSetup")}
        </Button>
        {toAttach.length > 0 || (showAttachment && attached.length === 0) ? (
          <Button
            variant="primary"
            disabled={toAttach.length === 0 || attachment.pending}
            pending={attachment.pending}
            onClick={attachSelected}
          >
            {t("runtime.saveWorkspaceAttachments")}
          </Button>
        ) : activeMachine && agentWorkspace && addAgent ? (
          <Button
            variant="primary"
            disabled={attachment.pending}
            onClick={() => addAgent(activeMachine.id, agentWorkspace)}
          >
            {t("runtime.addAgent")}
          </Button>
        ) : null}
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
                </div>
                <p className="onboarding-status-copy">
                  {!showAttachment && machine.workspaceIds.length === 0
                    ? t("runtime.machineOrgOnlyNoWriteDetail")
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
      {showAttachment && (
        <section
          className="onboarding-panel machine-workspace-attachments"
          aria-labelledby={workspacesHeading}
        >
          <div className="onboarding-panel-head">
            <h3 id={workspacesHeading}>
              <span className="machine-step-number" aria-hidden="true">
                3
              </span>
              {t("runtime.attachWorkspacesStep")}
            </h3>
          </div>
          <p className="muted onboarding-note">
            {t("runtime.attachWorkspacesDetail")}
          </p>
          <ul className="machine-workspace-options">
            {writable.map((space) => {
              const id = space.workspace_id;
              const attached = isAttached(id);
              return (
                <li key={id}>
                  <label className="machine-workspace-option">
                    <Checkbox
                      checked={attached || selectedWorkspaceIds.includes(id)}
                      disabled={attached || attachment.pending}
                      onChange={(event) => {
                        const checked = event.currentTarget.checked;
                        setSelectedWorkspaceIds((current) =>
                          checked
                            ? [...current, id]
                            : current.filter((value) => value !== id),
                        );
                      }}
                    />
                    <bdi>{space.name}</bdi>
                    {attached && (
                      <Pill tone="success">
                        {t("runtime.workspaceAttachmentAdded")}
                      </Pill>
                    )}
                  </label>
                </li>
              );
            })}
          </ul>
          {savedAttachments && (
            <p className="onboarding-note" role="status">
              {t("runtime.workspaceAttachmentsSaved")}
            </p>
          )}
          <ErrorState error={attachment.error} />
        </section>
      )}
    </>,
    footer,
    issue?.error || update.error || refreshError ? (
      <ErrorState error={issue?.error ?? update.error ?? refreshError} />
    ) : pollError ? (
      <ErrorState error={pollError} polite />
    ) : undefined,
  );
}
