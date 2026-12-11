import { WorkerEntrypoint } from "cloudflare:workers";

import {
  armFrom,
  coreFetch,
  isMutation,
  NEXT_WAKE,
  stripClientRouting,
  sweep,
} from "./transport";
import type { GatewayEnv } from "./transport";
import type { components } from "./generated/internal-api";
import { authenticated } from "./transport";

export { createInternalCoreClient } from "./transport";
export type { GatewayEnv } from "./transport";
export { CoreAppContainerDO } from "./container";
export { CoreSchedulerDO } from "./transport";
export { WorkspaceHubDO } from "./workspace-hub";

export type InternalJobResponse = components["schemas"]["InternalJobResponse"];
export type InternalTickRequest = components["schemas"]["InternalTickRequest"];
export type GatewayPushRequest = components["schemas"]["GatewayPushRequest"];
export type GatewayPushResponse = components["schemas"]["GatewayPushResponse"];

const BROWSER_WS = "/api/browser/v1/ws";
const MACHINE_WS = "/api/machine/v1/ws";

async function fetchPublic(
  request: Request,
  env: GatewayEnv,
  ctx: ExecutionContext,
): Promise<Response> {
  const url = new URL(request.url);
  if (url.pathname === "/internal" || url.pathname.startsWith("/internal/")) {
    return new Response(null, { status: 404 });
  }
  const forward = new Request(request);
  stripClientRouting(forward.headers);
  if (url.pathname === BROWSER_WS || url.pathname === MACHINE_WS) {
    const workspace = url.searchParams.get("workspace_id");
    if (workspace === null || !workspace || workspace.length > 64)
      return new Response(null, { status: 400 });
    return env.WORKSPACE_HUB.get(env.WORKSPACE_HUB.idFromName(workspace)).fetch(
      forward,
    );
  }
  forward.headers.set("x-owlspace-internal-public-host", url.host);
  if (url.pathname === "/api/mcp/v1") {
    forward.headers.set(
      "x-owlspace-internal-proxy-proof",
      env.INTERNAL_SHARED_SECRET,
    );
  }
  const mutating = isMutation(request.method);
  let response: Response;
  try {
    response = await coreFetch(env, forward, mutating);
  } catch {
    response = new Response(null, { status: 502 });
  }
  ctx.waitUntil(armFrom(env, response, mutating));
  const result = new Response(response.body, response);
  result.headers.delete(NEXT_WAKE);
  if (url.pathname === "/api/mcp/v1" && request.headers.has("authorization")) {
    result.headers.set("cache-control", "private, no-store");
  }
  return result;
}

/** Core callbacks use a separate private ingress, never the public handler. */
async function fetchPrivate(
  request: Request,
  env: GatewayEnv,
): Promise<Response> {
  const path = new URL(request.url).pathname;
  if (
    request.method !== "POST" ||
    (path !== "/internal/v1/ws/push" && path !== "/internal/v1/ws/kick")
  ) {
    return new Response(null, { status: 404 });
  }
  if (!authenticated(request, env)) return new Response(null, { status: 401 });
  const route = (await request
    .clone()
    .json()
    .catch(() => null)) as { workspace_id?: unknown } | null;
  if (
    typeof route?.workspace_id !== "string" ||
    !route.workspace_id ||
    route.workspace_id.length > 64
  ) {
    return new Response(null, { status: 400 });
  }
  return env.WORKSPACE_HUB.get(
    env.WORKSPACE_HUB.idFromName(route.workspace_id),
  ).fetch(request);
}

/** Compose these handlers behind downstream edge routes, assets, or private ingress. */
export function createOwlSpaceWorker() {
  return {
    fetch: fetchPublic,
    privateFetch: fetchPrivate,
    scheduled(
      _event: ScheduledController,
      env: GatewayEnv,
      ctx: ExecutionContext,
    ) {
      ctx.waitUntil(sweep(env, "maintenance"));
    },
  };
}

/** Optional binding for private Gateway control traffic. */
export class GatewayControlEntrypoint extends WorkerEntrypoint<GatewayEnv> {
  fetch(request: Request): Promise<Response> {
    return fetchPrivate(request, this.env);
  }
}
