import { PageLifecycle } from "./page-lifecycle.ts";
import { coalesceRecovery, reconnectDelay } from "./realtime-policy.ts";

export const FOCUS_REVALIDATE_MIN_AGE_MS = 60_000;

type WorkspaceTransport = {
  revalidate: () => Promise<boolean>;
  status: (_reconnecting: boolean) => void;
  refresh: (_topic: string) => Promise<unknown>;
  observe: (_isCurrent: () => boolean) => {
    files: () => Promise<unknown>;
    domains: (_topic: "workspace" | "organization") => Promise<unknown>;
    channels: () => Promise<unknown>;
  };
};

export function startWorkspaceSocket(
  workspace: string,
  { revalidate, status, refresh, observe }: WorkspaceTransport,
  host = window,
  createSocket = (_url: URL) => new WebSocket(_url),
  now = () => Date.now(),
) {
  let stopped = false;
  let socket: WebSocket | undefined;
  let socketOpened = false;
  let timer: number | undefined;
  let attempt = 0;
  let transportEpoch = 0;
  let urgentOnOpen = false;
  let lastSyncedAt: number | undefined;
  let lastRecoveryFailed = false;
  let fullRecoveryInFlight = false;
  const hasOpenSocket = () =>
    Boolean(
      socket &&
      socketOpened &&
      (socket.readyState === undefined || socket.readyState === 1),
    );
  const isFreshOpenTransport = () =>
    hasOpenSocket() &&
    !lastRecoveryFailed &&
    lastSyncedAt !== undefined &&
    now() - lastSyncedAt < FOCUS_REVALIDATE_MIN_AGE_MS;
  const visibility = observe(() => !stopped && lifecycle.phase !== "quiesced");
  let catchUpFiles = false;
  let refreshOrg = false;
  const recover = coalesceRecovery(async () => {
    if (stopped || lifecycle.phase === "quiesced") {
      fullRecoveryInFlight = false;
      return;
    }
    const epoch = transportEpoch;
    const carrier = socket;
    const doFiles = catchUpFiles;
    const doOrg = refreshOrg;
    catchUpFiles = false;
    refreshOrg = false;
    try {
      const hasWorkspace = await revalidate();
      if (stopped || epoch !== transportEpoch || carrier !== socket) return;
      lastRecoveryFailed = false;
      if (hasWorkspace) {
        if (doFiles) void visibility.files();
        void visibility.domains(doOrg ? "organization" : "workspace");
        if (doFiles && doOrg) lastSyncedAt = now();
      }
    } catch {
      if (!stopped && epoch === transportEpoch && carrier === socket) {
        lastRecoveryFailed = true;
      }
      /* Preserve the last authorized snapshot while offline. */
    } finally {
      if (!catchUpFiles || !refreshOrg) fullRecoveryInFlight = false;
    }
  }, now);
  function recoverTransport(urgent = false) {
    catchUpFiles = true;
    refreshOrg = true;
    fullRecoveryInFlight = true;
    void recover(urgent);
  }
  function connect() {
    if (stopped || socket || lifecycle.phase !== "active") return;
    const url = new URL("/api/browser/ws", host.location.origin);
    url.protocol = host.location.protocol === "https:" ? "wss:" : "ws:";
    url.searchParams.set("workspace_id", workspace);
    const current = createSocket(url);
    socket = current;
    socketOpened = false;
    const isCurrent = () => !stopped && socket === current;
    current.onopen = () => {
      if (!isCurrent()) return;
      socketOpened = true;
      const urgent = urgentOnOpen || attempt > 0;
      urgentOnOpen = false;
      attempt = 0;
      status(false);
      recoverTransport(urgent);
    };
    current.onmessage = ({ data }: MessageEvent<unknown>) => {
      if (!isCurrent() || typeof data !== "string") return;
      try {
        const hint: unknown = JSON.parse(data);
        if (
          typeof hint === "object" &&
          hint &&
          "scope" in hint &&
          typeof hint.scope === "string"
        ) {
          if (hint.scope === "organization" || hint.scope === "workspace") {
            if (hint.scope === "organization") refreshOrg = true;
            void visibility.files();
            void recover(true);
          } else if (hint.scope === "channels") void visibility.channels();
          else void refresh(hint.scope);
        }
      } catch {
        /* Transport heartbeats carry no invalidation. */
      }
    };
    current.onclose = () => {
      if (!isCurrent()) return;
      socket = undefined;
      socketOpened = false;
      fullRecoveryInFlight = false;
      transportEpoch++;
      if (lifecycle.phase !== "active") {
        urgentOnOpen = true;
        return;
      }
      status(true);
      recoverTransport();
      const delay = reconnectDelay(attempt++);
      timer = host.setTimeout(connect, delay);
    };
  }
  function focus() {
    if (lifecycle.phase !== "active") return;
    if (!socket) {
      host.clearTimeout(timer);
      attempt = 0;
      urgentOnOpen = true;
      connect();
      return;
    }
    if (!urgentOnOpen && !fullRecoveryInFlight && !isFreshOpenTransport()) {
      recoverTransport(true);
    }
  }
  function park() {
    transportEpoch++;
    host.clearTimeout(timer);
    const current = socket;
    socket = undefined;
    socketOpened = false;
    fullRecoveryInFlight = false;
    if (current) {
      current.onopen = current.onclose = current.onmessage = null;
      current.close();
    }
  }
  const lifecycle = new PageLifecycle(
    (phase, resumed) => {
      if (phase === "quiesced") {
        park();
        status(false);
      } else if (phase === "active") {
        host.clearTimeout(timer);
        if (resumed || !socket) {
          attempt = 0;
          urgentOnOpen = true;
        }
        connect();
        if (!urgentOnOpen && !fullRecoveryInFlight && !isFreshOpenTransport()) {
          recoverTransport(true);
        }
      }
    },
    host,
    now,
  );
  function stop() {
    stopped = true;
    lifecycle.dispose();
    host.removeEventListener("focus", focus);
    park();
  }
  status(false);
  connect();
  host.addEventListener("focus", focus);
  return stop;
}
