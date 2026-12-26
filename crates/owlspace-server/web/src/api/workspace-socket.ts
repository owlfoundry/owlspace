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
  let recoveryRunSeq = 0;
  let activeFullSync:
    | { runId: number; epoch: number; carrier: WebSocket | undefined }
    | undefined;
  const hasOpenSocket = () =>
    Boolean(
      socket &&
      socketOpened &&
      (socket.readyState === undefined || socket.readyState === 1),
    );
  const hasInFlightFullSync = () =>
    Boolean(
      activeFullSync &&
      activeFullSync.epoch === transportEpoch &&
      activeFullSync.carrier === socket,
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
    if (stopped || lifecycle.phase === "quiesced") return;
    const epoch = transportEpoch;
    const carrier = socket;
    const doFiles = catchUpFiles;
    const doOrg = refreshOrg;
    catchUpFiles = false;
    refreshOrg = false;
    const isFullSync = doFiles && doOrg;
    const runId = ++recoveryRunSeq;
    if (isFullSync) {
      activeFullSync = { runId, epoch, carrier };
    }
    try {
      const hasWorkspace = await revalidate();
      if (stopped || epoch !== transportEpoch || carrier !== socket) return;
      if (!hasWorkspace) {
        lastRecoveryFailed = false;
        return;
      }
      const [filesOk, domainsOk] = await Promise.all([
        doFiles ? visibility.files() : true,
        visibility.domains(doOrg ? "organization" : "workspace"),
      ]);
      if (stopped || epoch !== transportEpoch || carrier !== socket) return;
      if (filesOk === false || domainsOk === false) {
        lastRecoveryFailed = true;
        return;
      }
      if (isFullSync) {
        lastRecoveryFailed = false;
        lastSyncedAt = now();
      }
    } catch {
      if (!stopped && epoch === transportEpoch && carrier === socket) {
        lastRecoveryFailed = true;
      }
      /* Preserve the last authorized snapshot while offline. */
    } finally {
      if (activeFullSync?.runId === runId) {
        activeFullSync = undefined;
      }
    }
  }, now);
  function recoverTransport(urgent = false) {
    catchUpFiles = true;
    refreshOrg = true;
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
      urgentOnOpen = false;
      attempt = 0;
      status(false);
      // Every ws_open admission must complete an urgent post-open sync fence.
      recoverTransport(true);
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
            catchUpFiles = true;
            if (hint.scope === "organization") refreshOrg = true;
            void recover(true);
          } else if (hint.scope === "channels") {
            void visibility.channels().then(
              (ok) => {
                if (isCurrent() && ok === false) lastRecoveryFailed = true;
              },
              () => {
                if (isCurrent()) lastRecoveryFailed = true;
              },
            );
          } else {
            void refresh(hint.scope).then(
              (ok) => {
                if (isCurrent() && ok === false) lastRecoveryFailed = true;
              },
              () => {
                if (isCurrent()) lastRecoveryFailed = true;
              },
            );
          }
        }
      } catch {
        /* Transport heartbeats carry no invalidation. */
      }
    };
    current.onclose = () => {
      if (!isCurrent()) return;
      socket = undefined;
      socketOpened = false;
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
    if (!socketOpened) return;
    if (!urgentOnOpen && !hasInFlightFullSync() && !isFreshOpenTransport()) {
      recoverTransport(true);
    }
  }
  function park() {
    transportEpoch++;
    host.clearTimeout(timer);
    const current = socket;
    socket = undefined;
    socketOpened = false;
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
        if (!socketOpened) return;
        if (
          !urgentOnOpen &&
          !hasInFlightFullSync() &&
          !isFreshOpenTransport()
        ) {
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
