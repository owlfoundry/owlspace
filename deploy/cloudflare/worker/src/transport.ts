import { DurableObject } from "cloudflare:workers";
import createClient from "openapi-fetch";

import type { CoreAppContainerDO } from "./container";
import type { components, paths } from "./generated/internal-api";
import type { WorkspaceHubDO } from "./workspace-hub";

export interface GatewayEnv {
  INTERNAL_SHARED_SECRET: string;
  WORKSPACE_HUB: DurableObjectNamespace<WorkspaceHubDO>;
  CORE_SCHEDULER: DurableObjectNamespace<CoreSchedulerDO>;
  CORE_APP?: DurableObjectNamespace<CoreAppContainerDO>;
  CORE_REPLICA_COUNT?: number;
  CORE_REPLICA_PREFIX?: string;
  CORE_LOCATION_HINT?: string;
  MAX_BROWSER_WS_PER_WORKSPACE?: string;
  /** Optional trusted HTTP Core origin, e.g. a local Core fixture or an existing private pool. */
  CORE_ORIGIN?: string;
  CORE_CONTAINER_ENV?: Record<string, string>;
  CORE_CONTAINER_IMAGE?: string;
}

export const NEXT_WAKE = "x-owlspace-next-wake-at";
const FALLBACK_MS = 30_000;
const MUTATION_TIMEOUT_MS = 30_000;
const SWEEP_TIMEOUT_MS = 60_000;
const SWEEP_RECOVERY_MS = SWEEP_TIMEOUT_MS + 5_000;
const LOCATION_HINTS: ReadonlySet<string> = new Set<DurableObjectLocationHint>([
  "wnam",
  "enam",
  "sam",
  "weur",
  "eeur",
  "apac",
  "apac-ne",
  "apac-se",
  "oc",
  "afr",
  "me",
]);
const CORE_ORIGIN_NAME = "http://core";

export interface CoreClientOptions {
  baseUrl: string;
  internalSecret: string;
  fetchImpl?: typeof fetch;
}

export function createInternalCoreClient(options: CoreClientOptions) {
  const client = createClient<paths>({
    baseUrl: options.baseUrl,
    headers: { authorization: `Bearer ${options.internalSecret}` },
    ...(options.fetchImpl !== undefined ? { fetch: options.fetchImpl } : {}),
  });
  return {
    tick(body: components["schemas"]["InternalTickRequest"] = {}) {
      return client.POST("/internal/jobs/tick", { body });
    },
    maintenance() {
      return client.POST("/internal/jobs/maintenance");
    },
    auth(
      body: components["schemas"]["WsAuthRequest"],
      headers: Headers = new Headers(),
    ) {
      return client.POST("/internal/ws/auth", { body, headers });
    },
    event(body: {
      carrier: components["schemas"]["WsCarrier"];
      event:
        | Exclude<components["schemas"]["WsEvent"], { type: "machine_frame" }>
        | { type: "machine_frame"; frame: string };
    }) {
      const { carrier, event } = body;
      if (event.type !== "machine_frame") {
        return client.POST("/internal/ws/event", {
          body: { carrier, event },
          parseAs: "text",
        });
      }
      // Keep the validated JSON object verbatim, including integers beyond JS precision.
      // The serializer embeds it directly; only Core deserializes the business schema.
      return client.POST("/internal/ws/event", {
        body: body as unknown as components["schemas"]["WsEventRequest"],
        bodySerializer: () =>
          `{"carrier":${JSON.stringify(carrier)},"event":{"type":"machine_frame","frame":${event.frame}}}`,
        parseAs: "text",
      });
    },
  };
}

export function authenticated(request: Request, env: GatewayEnv): boolean {
  if (!env.INTERNAL_SHARED_SECRET) return false;
  const supplied = request.headers.get("authorization");
  if (!supplied) return false;
  const encoding = new TextEncoder();
  const left = encoding.encode(supplied);
  const right = encoding.encode(`Bearer ${env.INTERNAL_SHARED_SECRET}`);
  return (
    left.length === right.length && crypto.subtle.timingSafeEqual(left, right)
  );
}

export function stripClientRouting(headers: Headers): void {
  for (const [name] of [...headers]) {
    if (
      name.startsWith("x-owlspace-internal-") ||
      name === NEXT_WAKE ||
      name === "forwarded" ||
      name === "x-forwarded-host"
    )
      headers.delete(name);
  }
}

export function isMutation(method: string): boolean {
  return !["GET", "HEAD", "OPTIONS", "TRACE"].includes(method);
}

function requestCore(env: GatewayEnv, request: Request): Promise<Response> {
  const url = new URL(request.url);
  const mcp =
    url.pathname === "/api/mcp" && request.headers.has("authorization");
  const init: RequestInit = {
    redirect: "manual",
    ...(mcp ? { cache: "no-store" } : {}),
  };
  if (env.CORE_ORIGIN !== undefined) {
    const origin = new URL(env.CORE_ORIGIN);
    origin.pathname = url.pathname;
    origin.search = url.search;
    return fetch(new Request(origin, request), init);
  }
  if (!env.CORE_APP)
    return Promise.resolve(new Response(null, { status: 503 }));
  const count = Math.max(1, env.CORE_REPLICA_COUNT ?? 1);
  const configuredPrefix = env.CORE_REPLICA_PREFIX?.trim();
  const prefix =
    configuredPrefix && /^[A-Za-z0-9_-]+$/.test(configuredPrefix)
      ? configuredPrefix
      : "core";
  const id = env.CORE_APP.idFromName(
    `${prefix}-${Math.floor(Math.random() * count)}`,
  );
  const hint = env.CORE_LOCATION_HINT;
  const stub =
    hint !== undefined && LOCATION_HINTS.has(hint)
      ? env.CORE_APP.get(id, {
          locationHint: hint as DurableObjectLocationHint,
        })
      : env.CORE_APP.get(id);
  return stub.fetch(new Request(request, init));
}

export async function coreFetch(
  env: GatewayEnv,
  request: Request,
  mutating: boolean,
): Promise<Response> {
  if (!mutating) return requestCore(env, request);
  // Bound time to headers, not the lifetime of a successful request-scoped SSE stream.
  return withCoreBudget(MUTATION_TIMEOUT_MS, (signal) =>
    requestCore(
      env,
      new Request(request, {
        signal: AbortSignal.any([request.signal, signal]),
      }),
    ),
  );
}

export async function withCoreBudget<T>(
  milliseconds: number,
  work: (_signal: AbortSignal) => Promise<T>,
): Promise<T> {
  const abort = new AbortController();
  let timer: ReturnType<typeof setTimeout> | undefined;
  try {
    const timeout = new Promise<never>((_resolve, reject) => {
      timer = setTimeout(() => {
        abort.abort();
        reject(new Error("Core request timed out"));
      }, milliseconds);
    });
    return await Promise.race([work(abort.signal), timeout]);
  } finally {
    if (timer !== undefined) clearTimeout(timer);
  }
}

export function internalClient(
  env: GatewayEnv,
  wait: (_work: Promise<unknown>) => void,
) {
  return createInternalCoreClient({
    baseUrl: CORE_ORIGIN_NAME,
    internalSecret: env.INTERNAL_SHARED_SECRET,
    fetchImpl: async (input) => {
      const request = new Request(input);
      let response: Response;
      try {
        response = await coreFetch(env, request, true);
      } catch {
        response = new Response(null, { status: 503 });
      }
      wait(armFrom(env, response, true));
      return response;
    },
  });
}

function deadline(value: string | null | undefined): number | null {
  if (typeof value !== "string" || value.length === 0) return null;
  const timestamp = Date.parse(value);
  return Number.isFinite(timestamp) ? timestamp : null;
}

function schedulerFor(env: GatewayEnv) {
  return env.CORE_SCHEDULER.get(env.CORE_SCHEDULER.idFromName("core-jobs"));
}

export function arm(env: GatewayEnv, timestamp: number | null): Promise<void> {
  if (timestamp === null) return Promise.resolve();
  return schedulerFor(env).armEarlier(timestamp);
}

export function scheduleMaintenance(env: GatewayEnv): Promise<void> {
  return schedulerFor(env).scheduleMaintenance();
}

export async function armFrom(
  env: GatewayEnv,
  response: Response,
  mutating: boolean,
): Promise<void> {
  const hint = deadline(response.headers.get(NEXT_WAKE));
  const fallback =
    hint === null && mutating && response.status >= 500
      ? Date.now() + FALLBACK_MS
      : null;
  if (hint !== null || fallback !== null) {
    await schedulerFor(env).scheduleTick(hint, fallback);
  }
}

const OPERATIONS = ["tick", "maintenance"] as const;
type Operation = (typeof OPERATIONS)[number];
type SweepResult =
  { ok: true; next_wake_at: number | null } | { ok: false; hint?: number };

async function sweepDeadline(
  env: GatewayEnv,
  operation: Operation,
): Promise<SweepResult> {
  let hint: number | null = null;
  const failure = (): SweepResult =>
    hint === null ? { ok: false } : { ok: false, hint };
  try {
    return await withCoreBudget(SWEEP_TIMEOUT_MS, async (signal) => {
      const client = createInternalCoreClient({
        baseUrl: CORE_ORIGIN_NAME,
        internalSecret: env.INTERNAL_SHARED_SECRET,
        fetchImpl: async (input) => {
          const response = await requestCore(
            env,
            new Request(input, { signal }),
          );
          hint = deadline(response.headers.get(NEXT_WAKE));
          return response;
        },
      });
      const result = await client[operation]();
      if (!result.response.ok || !result.data) return failure();
      const next = result.data.next_wake_at;
      if (next === null) return { ok: true, next_wake_at: null };
      const at = deadline(next);
      return at === null ? failure() : { ok: true, next_wake_at: at };
    });
  } catch {
    return failure();
  }
}

type Retry = {
  failures: number;
  retryAt: number | null;
  activeUntil: number | null;
};
type Schedule = Record<Operation, Retry> & {
  tickHint: number | null;
  tickRequestedAt: number | null;
  tickFallbackAt?: number | null;
  maintenanceRequestedAt?: number | null;
};
const SCHEDULE_KEY = "schedule";
const RETRY_MS = [30_000, 60_000, 180_000, 300_000];
const RETRY_CAP_MS = 900_000;
const idle = (): Retry => ({ failures: 0, retryAt: null, activeUntil: null });
const emptySchedule = (tickHint: number | null): Schedule => ({
  tickHint,
  tickRequestedAt: null,
  maintenanceRequestedAt: null,
  tick: idle(),
  maintenance: idle(),
});

function earlier(left: number | null, right: number | null): number | null {
  return left === null ? right : right === null ? left : Math.min(left, right);
}

function maintenanceDueAt(state: Schedule): number | null {
  // A new cron request stays pending while a failed sweep backs off.
  return state.maintenance.retryAt ?? state.maintenanceRequestedAt ?? null;
}

function tickDueAt(state: Schedule): number | null {
  // An unknown mutation outcome is covered by a scheduled retry. Committed
  // deadlines and cron requests are independent of that failed operation.
  return earlier(
    earlier(state.tickHint, state.tickRequestedAt),
    state.tick.retryAt ?? state.tickFallbackAt ?? null,
  );
}

function nextAlarm(state: Schedule): number | null {
  const tick = state.tick.activeUntil ?? tickDueAt(state);
  const maintenance = state.maintenance.activeUntil ?? maintenanceDueAt(state);
  return earlier(tick, maintenance);
}

async function armStorage(
  storage: DurableObjectTransaction,
  existing: number | null,
  at: number | null,
): Promise<void> {
  if (at !== null && (existing === null || at < existing))
    await storage.setAlarm(at);
}

export class CoreSchedulerDO extends DurableObject<GatewayEnv> {
  async armEarlier(timestamp: number): Promise<void> {
    if (!Number.isFinite(timestamp)) return;
    await this.scheduleTick(timestamp, null);
  }

  async scheduleTick(
    hint: number | null,
    fallback: number | null,
  ): Promise<void> {
    await this.ctx.storage.transaction(async (storage) => {
      const existing = await storage.getAlarm();
      const saved = await storage.get<Schedule>(SCHEDULE_KEY);
      const state = saved ?? emptySchedule(existing);
      const nextHint = earlier(state.tickHint, hint);
      const previousFallback = state.tickFallbackAt ?? null;
      // A queued retry covers earlier unknown writes, but a running retry may
      // already have read the queue. Keep new uncertainty until it settles.
      const nextFallback =
        state.tick.retryAt === null || state.tick.activeUntil !== null
          ? earlier(previousFallback, fallback)
          : null;
      if (
        saved === undefined ||
        nextHint !== state.tickHint ||
        nextFallback !== previousFallback
      ) {
        state.tickHint = nextHint;
        state.tickFallbackAt = nextFallback;
        await storage.put(SCHEDULE_KEY, state);
      }
      await armStorage(storage, existing, nextAlarm(state));
    });
  }

  async scheduleMaintenance(): Promise<void> {
    const now = Date.now();
    await this.ctx.storage.transaction(async (storage) => {
      const existing = await storage.getAlarm();
      const state =
        (await storage.get<Schedule>(SCHEDULE_KEY)) ?? emptySchedule(existing);
      state.tickRequestedAt = earlier(state.tickRequestedAt, now);
      state.maintenanceRequestedAt = earlier(
        state.maintenanceRequestedAt ?? null,
        now,
      );
      await storage.put(SCHEDULE_KEY, state);
      await armStorage(storage, existing, nextAlarm(state));
    });
  }

  async alarm(): Promise<void> {
    const now = Date.now();
    const recoverAt = now + SWEEP_RECOVERY_MS;
    const due = await this.ctx.storage.transaction(async (storage) => {
      const existing = await storage.getAlarm();
      // An alarm from the previous storage format is an ordinary tick.
      const state =
        (await storage.get<Schedule>(SCHEDULE_KEY)) ?? emptySchedule(now);
      const tickHintDue = state.tickHint !== null && state.tickHint <= now;
      const tickRequestDue =
        state.tickRequestedAt !== null && state.tickRequestedAt <= now;
      const operations = OPERATIONS.filter((operation) => {
        const at =
          state[operation].activeUntil ??
          (operation === "maintenance"
            ? maintenanceDueAt(state)
            : tickDueAt(state));
        return at !== null && at <= now;
      });
      if (operations.includes("tick")) {
        if (tickHintDue) state.tickHint = null;
        if (tickRequestDue) state.tickRequestedAt = null;
        const fallback = state.tickFallbackAt ?? null;
        if (fallback !== null && fallback <= now) state.tickFallbackAt = null;
      }
      const maintenanceRequest = state.maintenanceRequestedAt ?? null;
      if (
        operations.includes("maintenance") &&
        maintenanceRequest !== null &&
        maintenanceRequest <= now
      ) {
        state.maintenanceRequestedAt = null;
      }
      // Save the recovery alarm before external I/O. A concurrently queued hint
      // can suppress the platform's automatic retry of an interrupted alarm.
      for (const operation of operations)
        state[operation].activeUntil = recoverAt;
      await storage.put(SCHEDULE_KEY, state);
      await armStorage(storage, existing, nextAlarm(state));
      return operations;
    });
    // Alarms on this DO are serialized. End the alarm after admission so a
    // hung sweep cannot hold the other operation's next wake behind its I/O.
    for (const operation of due) {
      this.ctx.waitUntil(
        (async () => {
          const result = await sweepDeadline(this.env, operation);
          await this.settle(operation, result, recoverAt);
        })().catch(() => {
          // A failed settlement leaves the persisted recovery deadline armed.
          console.error("Core scheduler could not settle sweep", operation);
        }),
      );
    }
  }

  private async settle(
    operation: Operation,
    result: SweepResult,
    recoverAt: number,
  ): Promise<void> {
    const completedAt = Date.now();
    const jitter = Math.floor(Math.random() * 1_000);
    await this.ctx.storage.transaction(async (storage) => {
      const existing = await storage.getAlarm();
      const state =
        (await storage.get<Schedule>(SCHEDULE_KEY)) ?? emptySchedule(existing);
      if (state[operation].activeUntil !== recoverAt) return;
      if (result.ok) {
        state[operation] = idle();
        state.tickHint = earlier(state.tickHint, result.next_wake_at);
      } else {
        const failures = Math.min(
          state[operation].failures + 1,
          RETRY_MS.length + 1,
        );
        const delay = Math.min(
          (RETRY_MS[failures - 1] ?? RETRY_CAP_MS) + jitter,
          RETRY_CAP_MS,
        );
        state[operation] = {
          failures,
          retryAt: completedAt + delay,
          activeUntil: null,
        };
        if (operation === "tick") state.tickFallbackAt = null;
        // A failing tick cannot requeue its own overdue snapshot. Maintenance
        // has an independent retry and can expose due work from its own commits.
        if (
          result.hint !== undefined &&
          (operation === "maintenance" || result.hint > completedAt)
        ) {
          state.tickHint = earlier(state.tickHint, result.hint);
        }
      }
      const next = nextAlarm(state);
      await storage.put(SCHEDULE_KEY, state);
      if (existing === recoverAt && next !== recoverAt) {
        // Only replace or remove our own recovery alarm. Every concurrent hint
        // or intent, including one at exactly recoverAt, is still in state.
        if (next === null) await storage.deleteAlarm();
        else await storage.setAlarm(next);
      } else {
        await armStorage(storage, existing, next);
      }
    });
  }
}
