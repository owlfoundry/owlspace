export type LocalMachineCandidate = {
  id: string;
  name: string;
  attached: boolean;
  reported: boolean;
  harnesses?: readonly string[];
};

export type MachineOnboardingPhase =
  "waiting" | "ambiguous" | "enrolled" | "reported";

export type MachineOnboardingState = {
  phase: MachineOnboardingPhase;
  detected: readonly LocalMachineCandidate[];
  selected: LocalMachineCandidate | undefined;
  showPicker: boolean;
  shouldPoll: boolean;
  shouldWarnOnClose: boolean;
  shouldWarnOnProceed: boolean;
};

export function deriveMachineOnboardingState({
  tokenIssued,
  machines,
  machinesReady,
  known,
  selection,
  refreshed,
}: {
  tokenIssued: boolean;
  machines: readonly LocalMachineCandidate[];
  machinesReady: boolean;
  known: ReadonlySet<string> | undefined;
  selection: string;
  refreshed: boolean;
}): MachineOnboardingState {
  const detected = known
    ? machines.filter((machine) => !known.has(machine.id))
    : [];
  const explicit = selection
    ? machines.find((machine) => machine.id === selection)
    : undefined;
  const uniqueDetected = detected.length === 1 ? detected[0] : undefined;
  const selected = explicit ?? uniqueDetected;
  const ambiguous = detected.length > 1 && !explicit;
  const phase: MachineOnboardingPhase = ambiguous
    ? "ambiguous"
    : !selected
      ? "waiting"
      : selected.reported
        ? "reported"
        : "enrolled";
  const showPicker =
    detected.length > 1 ||
    (!known && refreshed && machinesReady && machines.length > 0);
  return {
    phase,
    detected,
    selected,
    showPicker,
    shouldPoll: tokenIssued && phase !== "reported",
    shouldWarnOnClose: tokenIssued,
    shouldWarnOnProceed: tokenIssued && !selected,
  };
}

export type AgentPresence = "online" | "busy" | "offline" | "unknown";

export type AgentConnectionSnapshot = {
  name: string;
  credential_active: boolean;
  presence: AgentPresence;
};

export type AgentOnboardingPhase = "waiting" | "connected" | "online";

export type AgentOnboardingState = {
  phase: AgentOnboardingPhase;
  connected: boolean;
  presence: AgentPresence | undefined;
  shouldPoll: boolean;
  shouldWarnOnClose: boolean;
};

export function deriveAgentOnboardingState({
  codeIssued,
  agent,
}: {
  codeIssued: boolean;
  agent: AgentConnectionSnapshot | undefined;
}): AgentOnboardingState {
  if (!codeIssued) {
    return {
      phase: "waiting",
      connected: false,
      presence: undefined,
      shouldPoll: false,
      shouldWarnOnClose: false,
    };
  }
  if (!agent || !agent.credential_active) {
    return {
      phase: "waiting",
      connected: false,
      presence: agent?.presence,
      shouldPoll: true,
      shouldWarnOnClose: true,
    };
  }
  const live = agent.presence === "online" || agent.presence === "busy";
  return {
    phase: live ? "online" : "connected",
    connected: true,
    presence: agent.presence,
    shouldPoll: !live,
    shouldWarnOnClose: false,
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
