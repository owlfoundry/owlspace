import type { Schema } from "../../api/session";

export type DetectedRuntimeSummary = {
  harness: string;
  version?: string | null;
  available_channels: readonly string[];
};

export type LocalMachineCandidate = {
  id: string;
  name: string;
  workspaceIds: readonly string[];
  credentialActive: boolean;
  reported: boolean;
  observed?: Schema<"ObservedMachineRuntimeCapabilities"> | null | undefined;
  runtimes?: readonly DetectedRuntimeSummary[];
};

export type EnrollmentReceiptStatus =
  "pending" | "redeemed" | "expired" | "unavailable";

export type MachineOnboardingPhase =
  | "idle"
  | "waiting"
  | "expired"
  | "unavailable"
  | "enrolled"
  | "revoked"
  | "reported";

export type MachineRuntimeDiagnosis =
  "pending" | "empty" | "unverified_only" | "partial_verified" | "verified";

export type MachineOnboardingState = {
  phase: MachineOnboardingPhase;
  machine: LocalMachineCandidate | undefined;
  runtimeDiagnosis: MachineRuntimeDiagnosis;
  unverifiedHarnesses: readonly string[];
  shouldPollReceipt: boolean;
  shouldPollMachines: boolean;
  canRetryIssue: boolean;
};

export function diagnoseMachineRuntimes(
  reported: boolean,
  runtimes: readonly DetectedRuntimeSummary[] = [],
): {
  diagnosis: MachineRuntimeDiagnosis;
  unverifiedHarnesses: readonly string[];
} {
  if (!reported) {
    return { diagnosis: "pending", unverifiedHarnesses: [] };
  }
  if (runtimes.length === 0) {
    return { diagnosis: "empty", unverifiedHarnesses: [] };
  }
  const unverifiedHarnesses = runtimes
    .filter((runtime) => runtime.available_channels.length === 0)
    .map((runtime) => runtime.harness);
  if (unverifiedHarnesses.length === 0) {
    return { diagnosis: "verified", unverifiedHarnesses: [] };
  }
  if (unverifiedHarnesses.length === runtimes.length) {
    return { diagnosis: "unverified_only", unverifiedHarnesses };
  }
  return { diagnosis: "partial_verified", unverifiedHarnesses };
}

export function deriveMachineOnboardingState({
  setupId,
  receiptStatus,
  redeemedMachineId,
  machines,
}: {
  setupId: string | undefined;
  receiptStatus: EnrollmentReceiptStatus | undefined;
  redeemedMachineId: string | undefined;
  machines: readonly LocalMachineCandidate[];
}): MachineOnboardingState {
  if (!setupId) {
    return {
      phase: "idle",
      machine: undefined,
      runtimeDiagnosis: "pending",
      unverifiedHarnesses: [],
      shouldPollReceipt: false,
      shouldPollMachines: false,
      canRetryIssue: true,
    };
  }

  if (redeemedMachineId) {
    // Only bind to the exact machine ID confirmed by this setup_id's receipt.
    const machine = machines.find((entry) => entry.id === redeemedMachineId);
    if (!machine) {
      return {
        phase: "enrolled",
        machine: undefined,
        runtimeDiagnosis: "pending",
        unverifiedHarnesses: [],
        shouldPollReceipt: false,
        shouldPollMachines: true,
        canRetryIssue: false,
      };
    }
    if (!machine.credentialActive) {
      return {
        phase: "revoked",
        machine,
        runtimeDiagnosis: "pending",
        unverifiedHarnesses: [],
        shouldPollReceipt: false,
        shouldPollMachines: false,
        canRetryIssue: true,
      };
    }
    if (!machine.reported) {
      return {
        phase: "enrolled",
        machine,
        runtimeDiagnosis: "pending",
        unverifiedHarnesses: [],
        shouldPollReceipt: false,
        shouldPollMachines: true,
        canRetryIssue: false,
      };
    }
    const { diagnosis, unverifiedHarnesses } = diagnoseMachineRuntimes(
      true,
      machine.runtimes,
    );
    return {
      phase: "reported",
      machine,
      runtimeDiagnosis: diagnosis,
      unverifiedHarnesses,
      shouldPollReceipt: false,
      shouldPollMachines: false,
      canRetryIssue: false,
    };
  }

  if (receiptStatus === "expired") {
    return {
      phase: "expired",
      machine: undefined,
      runtimeDiagnosis: "pending",
      unverifiedHarnesses: [],
      shouldPollReceipt: false,
      shouldPollMachines: false,
      canRetryIssue: true,
    };
  }

  if (receiptStatus === "unavailable") {
    return {
      phase: "unavailable",
      machine: undefined,
      runtimeDiagnosis: "pending",
      unverifiedHarnesses: [],
      shouldPollReceipt: false,
      shouldPollMachines: false,
      canRetryIssue: true,
    };
  }

  return {
    phase: "waiting",
    machine: undefined,
    runtimeDiagnosis: "pending",
    unverifiedHarnesses: [],
    shouldPollReceipt: true,
    shouldPollMachines: false,
    canRetryIssue: false,
  };
}

export type AgentPresence = "online" | "busy" | "offline" | "unknown";

export type AgentConnectionSnapshot = {
  name: string;
  credential_active: boolean;
  presence: AgentPresence;
  dm_eligible?: boolean;
  response_eligible?: boolean;
  delivery_purposes?: readonly string[];
  owner_can_write?: boolean;
  observed_runtime_state?: Schema<"ObservedAgentRuntimeState"> | null;
};

export type AgentOnboardingPhase =
  | "idle"
  | "waiting"
  | "expired"
  | "revoked"
  | "removed"
  | "access_lost"
  | "connected"
  | "online";

export type AgentReplyEligibility =
  "eligible" | "owner_read_only" | "no_attention" | "ineligible" | "unknown";

export type AgentOnboardingState = {
  phase: AgentOnboardingPhase;
  connected: boolean;
  presence: AgentPresence | undefined;
  observedHarness: string | undefined;
  observedChannel: string | undefined;
  runtimeSource: Schema<"RuntimeConfigSource"> | undefined;
  runtimeReported: boolean;
  dmEligible: boolean;
  replyEligibility: AgentReplyEligibility;
  canReply: boolean;
  shouldPoll: boolean;
  shouldWarnOnClose: boolean;
  canRegenerate: boolean;
};

function inactiveAgentState(
  phase: "idle" | "waiting" | "expired" | "revoked" | "removed" | "access_lost",
  {
    presence,
    shouldPoll = false,
    shouldWarnOnClose = false,
    canRegenerate = false,
  }: {
    presence?: AgentPresence | undefined;
    shouldPoll?: boolean;
    shouldWarnOnClose?: boolean;
    canRegenerate?: boolean;
  } = {},
): AgentOnboardingState {
  return {
    phase,
    connected: false,
    presence,
    observedHarness: undefined,
    observedChannel: undefined,
    runtimeSource: undefined,
    runtimeReported: false,
    dmEligible: false,
    replyEligibility: "unknown",
    canReply: false,
    shouldPoll,
    shouldWarnOnClose,
    canRegenerate,
  };
}

function classifyReplyEligibility(
  agent: AgentConnectionSnapshot,
): AgentReplyEligibility {
  if (agent.response_eligible === true) return "eligible";
  if (agent.owner_can_write === false) return "owner_read_only";
  if (
    agent.delivery_purposes !== undefined &&
    !agent.delivery_purposes.includes("attention")
  ) {
    return "no_attention";
  }
  if (agent.response_eligible === false) return "ineligible";
  return "unknown";
}

export function deriveAgentOnboardingState({
  codeIssued,
  hasCode = true,
  wasActivated = false,
  agentMissing = false,
  expired = false,
  accessLost = false,
  agent,
}: {
  codeIssued: boolean;
  hasCode?: boolean;
  wasActivated?: boolean;
  agentMissing?: boolean;
  expired?: boolean;
  accessLost?: boolean;
  agent: AgentConnectionSnapshot | undefined;
}): AgentOnboardingState {
  if (!codeIssued) {
    return inactiveAgentState("idle");
  }

  if (accessLost && !agent?.credential_active) {
    return inactiveAgentState("access_lost", { presence: agent?.presence });
  }

  if (agentMissing && !agent) {
    return inactiveAgentState("removed");
  }

  if (!agent || !agent.credential_active) {
    if (wasActivated) {
      return inactiveAgentState("revoked", {
        presence: agent?.presence,
        canRegenerate: true,
      });
    }
    if (expired || !hasCode) {
      return inactiveAgentState("expired", {
        presence: agent?.presence,
        canRegenerate: true,
      });
    }
    return inactiveAgentState("waiting", {
      presence: agent?.presence,
      shouldPoll: true,
      shouldWarnOnClose: true,
    });
  }

  const live = agent.presence === "online" || agent.presence === "busy";
  const observedHarness =
    agent.observed_runtime_state?.effective.harness?.trim() || undefined;
  const observedChannel =
    agent.observed_runtime_state?.effective.channel?.trim() || undefined;
  const runtimeSource = agent.observed_runtime_state?.config_source;
  const runtimeReported = Boolean(observedHarness);
  const dmEligible = agent.dm_eligible === true;
  const replyEligibility = classifyReplyEligibility(agent);
  // Positive reply readiness requires live presence, an active credential,
  // explicit server dm_eligible=true and response_eligible=true, and an
  // observed runtime. Offline, unknown presence, or historical reports never
  // imply live readiness.
  const canReply =
    live &&
    agent.credential_active &&
    dmEligible &&
    replyEligibility === "eligible" &&
    runtimeReported;

  return {
    phase: live ? "online" : "connected",
    connected: true,
    presence: agent.presence,
    observedHarness,
    observedChannel,
    runtimeSource,
    runtimeReported,
    dmEligible,
    replyEligibility,
    canReply,
    shouldPoll: !live && !accessLost,
    shouldWarnOnClose: false,
    canRegenerate: false,
  };
}

export type PromptCopyState = {
  status: "idle" | "copied" | "failed";
  previewOpen: boolean;
};

export function initialPromptCopyState(): PromptCopyState {
  return { status: "idle", previewOpen: false };
}

export function applyPromptCopyResult(
  state: PromptCopyState,
  copied: boolean,
): PromptCopyState {
  return copied
    ? { ...state, status: "copied" }
    : { status: "failed", previewOpen: true };
}

export function togglePromptPreview(state: PromptCopyState): PromptCopyState {
  return { ...state, previewOpen: !state.previewOpen };
}

export function resetCopiedFeedback(state: PromptCopyState): PromptCopyState {
  return state.status === "copied" ? { ...state, status: "idle" } : state;
}

export type PollingClock = {
  setTimeout: (_fn: () => void, _ms: number) => ReturnType<typeof setTimeout>;
  clearTimeout: (_id: ReturnType<typeof setTimeout>) => void;
};

export type VisibilitySource = {
  readonly hidden: boolean;
  addEventListener: (_type: "visibilitychange", _listener: () => void) => void;
  removeEventListener: (
    _type: "visibilitychange",
    _listener: () => void,
  ) => void;
};

export const ONBOARDING_POLL_INTERVAL_MS = 2500;

export function startVisibilityPolling({
  poll,
  intervalMs = ONBOARDING_POLL_INTERVAL_MS,
  visibility = document,
  clock = globalThis,
  onError,
  onSuccess,
}: {
  poll: () => Promise<unknown>;
  intervalMs?: number;
  visibility?: VisibilitySource;
  clock?: PollingClock;
  onError?: (_error: unknown) => void;
  onSuccess?: () => void;
}): () => void {
  let stopped = false;
  let inFlight = false;
  let timer: ReturnType<typeof setTimeout> | undefined;

  const clearTimer = () => {
    if (timer !== undefined) {
      clock.clearTimeout(timer);
      timer = undefined;
    }
  };

  const schedule = () => {
    if (stopped || visibility.hidden || timer !== undefined) return;
    timer = clock.setTimeout(() => {
      timer = undefined;
      void run();
    }, intervalMs);
  };

  const run = async () => {
    if (stopped || visibility.hidden || inFlight) return;
    inFlight = true;
    try {
      await poll();
      if (!stopped) onSuccess?.();
    } catch (error) {
      if (!stopped) onError?.(error);
    } finally {
      inFlight = false;
      if (!stopped && !visibility.hidden) schedule();
    }
  };

  const handleVisibility = () => {
    if (stopped) return;
    if (visibility.hidden) {
      clearTimer();
    } else {
      clearTimer();
      void run();
    }
  };

  visibility.addEventListener("visibilitychange", handleVisibility);
  if (!visibility.hidden) schedule();

  return () => {
    stopped = true;
    clearTimer();
    visibility.removeEventListener("visibilitychange", handleVisibility);
  };
}
