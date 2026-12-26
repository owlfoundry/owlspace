import { useEffect, useRef, useSyncExternalStore } from "react";

export const INTERACTIVE_POLL_IDLE_MS = 120_000;
const TIMER_RESCHEDULE_MIN_DELTA_MS = 2_000;

export type PollingActivityGate = {
  isActive: () => boolean;
  subscribe: (_listener: () => void) => () => void;
  dispose: () => void;
};

type PollingHost = Pick<
  Window,
  | "document"
  | "addEventListener"
  | "removeEventListener"
  | "setTimeout"
  | "clearTimeout"
>;

export function createPollingActivityGate(
  host: PollingHost = window,
  now: () => number = Date.now,
  idleMs = INTERACTIVE_POLL_IDLE_MS,
): PollingActivityGate {
  const doc = host.document;
  const listeners = new Set<() => void>();
  const isForeground = () =>
    doc.visibilityState === "visible" &&
    (typeof doc.hasFocus !== "function" || doc.hasFocus());

  let lastInputAt = isForeground() ? now() : -Infinity;
  let active = isForeground();
  let timer: number | undefined;
  let scheduledFor = -Infinity;
  let disposed = false;

  const clearTimer = () => {
    if (timer !== undefined) {
      host.clearTimeout(timer);
      timer = undefined;
      scheduledFor = -Infinity;
    }
  };

  const notify = () => {
    listeners.forEach((listener) => listener());
  };

  const computeActive = (currentTime: number) =>
    !disposed && isForeground() && currentTime - lastInputAt < idleMs;

  const scheduleCutoff = (currentTime: number) => {
    const deadline = lastInputAt + idleMs;
    const remaining = deadline - currentTime;
    if (remaining <= 0) {
      clearTimer();
      return;
    }
    if (
      timer !== undefined &&
      Math.abs(deadline - scheduledFor) < TIMER_RESCHEDULE_MIN_DELTA_MS
    ) {
      return;
    }
    clearTimer();
    scheduledFor = deadline;
    timer = host.setTimeout(() => {
      timer = undefined;
      scheduledFor = -Infinity;
      sync();
    }, remaining);
  };

  const sync = () => {
    const currentTime = now();
    const nextActive = computeActive(currentTime);
    if (nextActive) {
      scheduleCutoff(currentTime);
    } else {
      clearTimer();
    }
    if (nextActive !== active) {
      active = nextActive;
      notify();
    }
  };

  const onUserInput = (event?: Event) => {
    if (disposed || event?.isTrusted === false) return;
    if (!isForeground()) {
      sync();
      return;
    }
    lastInputAt = now();
    sync();
  };

  const onVisibilityOrBlur = (event?: Event) => {
    if (disposed || event?.isTrusted === false) return;
    sync();
  };

  const inputEvents = [
    "pointerdown",
    "pointermove",
    "keydown",
    "wheel",
    "scroll",
    "touchstart",
  ] as const;

  for (const name of inputEvents) {
    doc.addEventListener(name, onUserInput, { capture: true, passive: true });
  }
  doc.addEventListener("visibilitychange", onVisibilityOrBlur);
  host.addEventListener("focus", onUserInput);
  host.addEventListener("blur", onVisibilityOrBlur);

  if (active) {
    scheduleCutoff(now());
  }

  return {
    isActive: () => {
      const current = computeActive(now());
      if (!current && active) {
        active = false;
        clearTimer();
      }
      return current;
    },
    subscribe: (listener) => {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
    dispose: () => {
      if (disposed) return;
      disposed = true;
      active = false;
      clearTimer();
      listeners.clear();
      for (const name of inputEvents) {
        doc.removeEventListener(name, onUserInput, { capture: true });
      }
      doc.removeEventListener("visibilitychange", onVisibilityOrBlur);
      host.removeEventListener("focus", onUserInput);
      host.removeEventListener("blur", onVisibilityOrBlur);
    },
  };
}

let sharedGate: PollingActivityGate | undefined;
let sharedSubscribers = 0;

function subscribeSharedGate(listener: () => void) {
  if (!sharedGate) {
    sharedGate = createPollingActivityGate();
  }
  sharedSubscribers += 1;
  const unsubscribe = sharedGate.subscribe(listener);
  return () => {
    unsubscribe();
    sharedSubscribers -= 1;
    if (sharedSubscribers <= 0) {
      sharedSubscribers = 0;
      sharedGate?.dispose();
      sharedGate = undefined;
    }
  };
}

function getSharedActiveSnapshot() {
  if (sharedGate) return sharedGate.isActive();
  if (typeof document === "undefined") return false;
  return (
    document.visibilityState === "visible" &&
    (typeof document.hasFocus !== "function" || document.hasFocus())
  );
}

export function useInteractivePollInterval(
  intervalMs = 45_000,
): number | false {
  const active = useSyncExternalStore(
    subscribeSharedGate,
    getSharedActiveSnapshot,
    () => false,
  );
  return active ? intervalMs : false;
}

export function useResumeAfterIdlePoll(
  active: boolean,
  enabled: boolean,
  dataUpdatedAt: number,
  intervalMs: number,
  refetch: () => unknown,
) {
  const wasActive = useRef(active);
  useEffect(() => {
    const resumed = !wasActive.current && active;
    wasActive.current = active;
    if (
      resumed &&
      enabled &&
      dataUpdatedAt > 0 &&
      Date.now() - dataUpdatedAt >= intervalMs
    ) {
      void refetch();
    }
  }, [active, enabled, dataUpdatedAt, intervalMs, refetch]);
}
