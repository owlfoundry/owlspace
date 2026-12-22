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
  MAX_BROWSER_WS_PER_WORKSPACE?: string;
  /** Optional trusted HTTP Core origin, e.g. a local Core fixture or an existing private pool. */
  CORE_ORIGIN?: string;
  CORE_CONTAINER_ENV?: Record<string, string>;
  CORE_CONTAINER_IMAGE?: string;
}

export const NEXT_WAKE = "x-owlspace-next-wake-at";
const FALLBACK_MS = 30_000;
const MUTATION_TIMEOUT_MS = 30_000;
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
    event(body: components["schemas"]["WsEventRequest"]) {
      return client.POST("/internal/ws/event", { body, parseAs: "text" });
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
  const stub = env.CORE_APP.get(
    env.CORE_APP.idFromName(`core-${Math.floor(Math.random() * count)}`),
  );
  return stub.fetch(new Request(request, init));
}

export async function coreFetch(
  env: GatewayEnv,
  request: Request,
  mutating: boolean,
): Promise<Response> {
  if (!mutating) return requestCore(env, request);
  const abort = new AbortController();
  const bounded = new Request(request, {
    signal: AbortSignal.any([request.signal, abort.signal]),
  });
  let timer: ReturnType<typeof setTimeout> | undefined;
  try {
    // Bound time to headers, not the lifetime of a successful request-scoped SSE stream.
    const timeout = new Promise<never>((_resolve, reject) => {
      timer = setTimeout(() => {
        abort.abort();
        reject(new Error("Core request timed out"));
      }, MUTATION_TIMEOUT_MS);
    });
    return await Promise.race([requestCore(env, bounded), timeout]);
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
  if (!value) return null;
  const timestamp = Date.parse(value);
  return Number.isFinite(timestamp) ? timestamp : null;
}

export function arm(env: GatewayEnv, timestamp: number | null): Promise<void> {
  if (timestamp === null) return Promise.resolve();
  return env.CORE_SCHEDULER.get(
    env.CORE_SCHEDULER.idFromName("core-jobs"),
  ).armEarlier(timestamp);
}

export async function armFrom(
  env: GatewayEnv,
  response: Response,
  mutating: boolean,
): Promise<void> {
  const hint = deadline(response.headers.get(NEXT_WAKE));
  const fallback =
    mutating && response.status >= 500 ? Date.now() + FALLBACK_MS : null;
  await arm(
    env,
    hint === null
      ? fallback
      : fallback === null
        ? hint
        : Math.min(hint, fallback),
  );
}

async function sweepDeadline(
  env: GatewayEnv,
  operation: "tick" | "maintenance",
): Promise<number | null> {
  try {
    const client = createInternalCoreClient({
      baseUrl: CORE_ORIGIN_NAME,
      internalSecret: env.INTERNAL_SHARED_SECRET,
      fetchImpl: (input) => coreFetch(env, new Request(input), true),
    });
    const result = await client[operation]();
    if (!result.response.ok || !result.data) {
      const fallback = Date.now() + FALLBACK_MS;
      const hint = deadline(result.response.headers.get(NEXT_WAKE));
      return hint === null ? fallback : Math.min(hint, fallback);
    }
    const next = result.data.next_wake_at;
    if (next === null) return null;
    return deadline(next) ?? Date.now() + FALLBACK_MS;
  } catch {
    return Date.now() + FALLBACK_MS;
  }
}

export async function sweep(
  env: GatewayEnv,
  operation: "tick" | "maintenance",
): Promise<void> {
  await arm(env, await sweepDeadline(env, operation));
}

export class CoreSchedulerDO extends DurableObject<GatewayEnv> {
  async armEarlier(timestamp: number): Promise<void> {
    if (!Number.isFinite(timestamp)) return;
    await this.ctx.storage.transaction(async (storage) => {
      const existing = await storage.getAlarm();
      if (existing === null || timestamp < existing)
        await storage.setAlarm(timestamp);
    });
  }

  async alarm(): Promise<void> {
    const next = await sweepDeadline(this.env, "tick");
    if (next !== null) await this.armEarlier(next);
  }
}
