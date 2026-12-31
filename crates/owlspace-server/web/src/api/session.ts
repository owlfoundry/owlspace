import { accountKey } from "./query-keys.ts";
import { ValidationError } from "../i18n/validation-error.ts";
import {
  QueryCache,
  QueryClient,
  queryOptions,
  useQuery,
} from "@tanstack/react-query";
import type { Middleware } from "openapi-fetch";
import { useEffect, useSyncExternalStore } from "react";

import type { components } from "../generated/browser-api";

import { cacheOwlAuthConfig, readOwlAuthConfig } from "./owlauth-config-cache";
import { completeSetup, setupQueryKey } from "./setup-cache";
import { createBrowserClient } from "./client";
import { sameOriginPath } from "../shell/extension-surfaces";
import { renewalDelay, watchSessionActivity } from "./session-activity";
import {
  clearDiscussionChildren,
  clearRuntimeAuthorityCache,
  createAuthorityEpochs,
  requestAuthorityScope,
  type AuthorityScope,
} from "./runtime-authority";

export type Schema<T extends keyof components["schemas"]> =
  components["schemas"][T];

export const basePath = new URL(document.baseURI).pathname;
export const appUrl = (path: string) =>
  new URL(`${basePath}${path.replace(/^\//, "")}`, location.origin).href;

const raw = createBrowserClient();
export const api = createBrowserClient();
export const queryClient = new QueryClient({
  defaultOptions: {
    queries: {
      retry: false,
      staleTime: 15_000,
      refetchOnWindowFocus: false,
    },
  },
  queryCache: new QueryCache({
    onError(error, query) {
      if (query.meta?.clearOnAccessLoss && isReadDenied(error)) {
        const prior = query.state.data;
        query.setState({ data: undefined, dataUpdatedAt: 0 });
        clearDiscussionChildren(queryClient, query.queryKey, prior);
      }
    },
  }),
});

const epochs = createAuthorityEpochs();
export const identityEpoch = epochs.identityEpoch;
export const authorityGeneration = epochs.authorityGeneration;
export const scopeGeneration = epochs.scopeGeneration;
let active: Schema<"SessionContext"> | null = null;
let abortIdleRenewal: (() => void) | undefined;
let signingOut: number | undefined;
let pending:
  | { task: Promise<Schema<"SessionContext"> | null>; abort: AbortController }
  | undefined;
const subscribers = new Set<() => void>();
const subscribe = (notify: () => void) => {
  subscribers.add(notify);
  return () => subscribers.delete(notify);
};
export const useIdentityEpoch = () =>
  useSyncExternalStore(subscribe, identityEpoch, identityEpoch);
export const useScopeGeneration = (scope: AuthorityScope) => {
  const snapshot = () => epochs.scopeGeneration(scope);
  return useSyncExternalStore(subscribe, snapshot, snapshot);
};

const channel =
  typeof BroadcastChannel === "undefined"
    ? null
    : new BroadcastChannel("owlspace.session");
const identityCleanups = new Set<() => void>();
export function onIdentityCleared(cleanup: () => void) {
  identityCleanups.add(cleanup);
  return () => {
    identityCleanups.delete(cleanup);
  };
}

const requests = new WeakMap<Request, () => void>();

function authorityFence(scopes: AuthorityScope[]) {
  const start = identityEpoch();
  const generations = scopes.map(epochs.scopeGeneration);
  return () => {
    if (
      start !== identityEpoch() ||
      scopes.some(
        (scope, index) => epochs.scopeGeneration(scope) !== generations[index],
      )
    )
      throw stale();
  };
}
const mutations = new Set(["POST", "PUT", "PATCH", "DELETE"]);
const stale = () => new DOMException("The session changed", "AbortError");

// A browser permission operation can outlive the account that initiated it.
export function sessionProof(account: string, ...scopes: AuthorityScope[]) {
  const check = authorityFence(scopes);
  const token = active?.csrf_token;
  return () => {
    check();
    if (!token || active?.account_id !== account || active.csrf_token !== token)
      throw stale();
    return { "x-owlspace-csrf": token };
  };
}

export type SessionProof = ReturnType<typeof sessionProof>;

/** Hold one identity and Workspace authority across a user action's requests. */
export async function scopedSessionProof(scope: AuthorityScope) {
  const check = authorityFence([scope]);
  const session = active ?? (await readSession());
  check();
  if (!session) throw stale();
  return sessionProof(session.account_id, scope);
}

export function clearIdentity(broadcast = true) {
  epochs.clearIdentity();
  identityCleanups.forEach((cleanup) => cleanup());
  active = null;
  pending?.abort.abort();
  pending = undefined;
  void queryClient.cancelQueries();
  queryClient.clear();
  void navigator.clearAppBadge?.().catch(() => {});
  if (broadcast) channel?.postMessage("session-changed");
  subscribers.forEach((notify) => notify());
}
function revalidateAfterIdentityHint() {
  // The cookie may have changed while the old session read was in flight.
  clearIdentity(false);
  void revalidateSession().catch(() => {});
}
channel?.addEventListener("message", (event: MessageEvent<unknown>) => {
  if (event.data === "session-changed") revalidateAfterIdentityHint();
});
window.addEventListener("pageshow", (event) => {
  if (event.persisted) revalidateAfterIdentityHint();
});

export class ApiError extends Error {
  readonly code: string | undefined;

  constructor(
    readonly status: number,
    code?: string,
  ) {
    super(
      (
        {
          400: "Check your entries and try again.",
          401: "The credentials are incorrect or your session has expired.",
          403: "This action is not allowed for the current account or session.",
          404: "This item is no longer available to your account.",
          409: "This action conflicts with the current state. Reload and try again.",
          429: "Too many attempts. Wait a little and try again.",
        } as Record<number, string>
      )[status] ?? "OwlSpace could not complete the request. Try again.",
    );
    this.code = code;
  }
}

export class QuotaError extends ApiError {
  readonly quota: Schema<"QuotaExceeded">;

  constructor(quota: Schema<"QuotaExceeded">) {
    super(409, "quota_exceeded");
    this.quota = quota;
  }
}

function quotaDetails(error: unknown): Schema<"QuotaExceeded"> | undefined {
  if (!error || typeof error !== "object") return;
  const { code, limit, current, metric, scope, manage_url } = error as Partial<
    Schema<"QuotaExceeded">
  > & { code?: unknown };
  if (
    code === "quota_exceeded" &&
    typeof limit === "number" &&
    typeof metric === "string" &&
    typeof scope === "string"
  ) {
    return {
      limit,
      metric,
      scope,
      ...(typeof current === "number" && { current }),
      ...(typeof manage_url === "string" &&
        sameOriginPath(manage_url) && { manage_url }),
    };
  }
}

export const isReadDenied = (
  error: unknown,
): error is ApiError & { status: 403 | 404 } =>
  error instanceof ApiError && (error.status === 403 || error.status === 404);

export function ensureOk(response: Response) {
  if (!response.ok) throw new ApiError(response.status);
}

export function apiErrorCode(error: unknown) {
  return error &&
    typeof error === "object" &&
    "code" in error &&
    typeof error.code === "string"
    ? error.code
    : undefined;
}

export function checkApiResult(result: {
  response: Response;
  error?: unknown;
}) {
  if (result.response.ok) return;
  const quota =
    result.response.status === 409 ? quotaDetails(result.error) : undefined;
  if (quota) throw new QuotaError(quota);
  throw new ApiError(result.response.status, apiErrorCode(result.error));
}

export function required<T>(result: {
  data?: T;
  error?: unknown;
  response: Response;
}): T {
  checkApiResult(result);
  if (result.data === undefined)
    throw new ValidationError("validation.emptyResponse");
  return result.data;
}

function seedEmbeddedCapabilities(
  epoch: number,
  session: Schema<"SessionContext"> | null,
) {
  if (session?.capabilities) {
    queryClient.setQueryData(
      accountKey("capabilities", "discovery", { epoch, authenticated: true }),
      session.capabilities,
    );
  }
}

function readSession() {
  if (pending) return pending.task;
  const start = identityEpoch();
  const abort = new AbortController();
  const task = raw
    .GET("/api/browser/auth/session", {
      signal: abort.signal,
      cache: "no-store",
    })
    .then((result) => {
      if (abort.signal.aborted || start !== identityEpoch()) throw stale();
      const current = result.response.status === 401 ? null : required(result);
      const previous = active;
      if (
        previous &&
        (previous.account_id !== current?.account_id ||
          previous.csrf_token !== current.csrf_token)
      ) {
        clearIdentity(false);
        active = current;
        const nextEpoch = identityEpoch();
        seedEmbeddedCapabilities(nextEpoch, current);
        queryClient.setQueryData(
          accountKey("session", "current", { epoch: nextEpoch }),
          current,
        );
        return current;
      }
      active = current;
      seedEmbeddedCapabilities(start, current);
      if (previous && current) {
        const changes = epochs.update(previous, current);
        if (changes.length) {
          clearRuntimeAuthorityCache(queryClient, changes);
          seedEmbeddedCapabilities(start, current);
          queryClient.setQueryData(
            accountKey("session", "current", { epoch: start }),
            current,
          );
          subscribers.forEach((notify) => notify());
        }
      }
      return current;
    });
  pending = { task, abort };
  const settled = () => {
    if (pending?.task === task) pending = undefined;
  };
  void task.then(settled, settled);
  return task;
}

export async function revalidateSession() {
  const start = identityEpoch();
  const current = await readSession();
  if (start === identityEpoch())
    queryClient.setQueryData(
      accountKey("session", "current", { epoch: start }),
      current,
    );
  return current;
}

// A committed mutation must observe a read that started after the commit.
export async function refreshSessionAfterMutation() {
  const start = identityEpoch();
  void queryClient.cancelQueries({
    queryKey: accountKey("session", "current", { epoch: start }),
    exact: true,
  });
  pending?.abort.abort();
  pending = undefined;
  const current = await readSession();
  if (start !== identityEpoch()) throw stale();
  queryClient.setQueryData(
    accountKey("session", "current", { epoch: start }),
    current,
  );
  return current;
}

export async function refreshLocalizedDiscovery() {
  const locale = document.documentElement.lang;
  const epoch = identityEpoch();
  const current = () =>
    epoch === identityEpoch() && locale === document.documentElement.lang;
  const sessionRead = pending?.task;
  const refreshSession = Boolean(active || sessionRead);
  const key = accountKey("capabilities", "discovery", { epoch });
  void queryClient.cancelQueries({ queryKey: key });
  // Keep embedded data fresh until the session query replaces it. A new sidebar
  // observer must not start a competing standalone read in the meantime.
  const standalone = {
    queryKey: active?.capabilities
      ? accountKey("capabilities", "discovery", { epoch, authenticated: false })
      : key,
  };
  void queryClient.invalidateQueries({ ...standalone, refetchType: "none" });
  // Let an authority read already in flight finish; a committed mutation may
  // be waiting on it. The tracked replacement uses the current language.
  if (sessionRead) await sessionRead.catch(() => {});
  if (!current()) return;
  if (refreshSession)
    await queryClient.invalidateQueries({
      queryKey: accountKey("session", "current", { epoch }),
      exact: true,
    });
  if (!current()) return;
  // A successful session read seeds current embedded capabilities. Refetch only
  // observers that still need standalone discovery (anonymous or older Core).
  await queryClient.refetchQueries({
    ...standalone,
    type: "active",
    stale: true,
  });
}

export async function reloadSession() {
  await queryClient.invalidateQueries({
    queryKey: accountKey("session", "current"),
  });
}

export async function logoutSession() {
  const start = identityEpoch();
  signingOut = start;
  abortIdleRenewal?.();
  try {
    const { response } = await api.DELETE("/api/browser/auth/session");
    ensureOk(response);
    if (start === identityEpoch()) clearIdentity();
  } finally {
    if (signingOut === start) signingOut = undefined;
  }
}

api.use({
  async onRequest({ request }) {
    const scope = requestAuthorityScope(new URL(request.url).pathname);
    const check = authorityFence(scope ? [scope] : []);
    requests.set(request, check);
    if (mutations.has(request.method)) {
      const current = active ?? (await readSession());
      check();
      const proof = request.headers.get("x-owlspace-csrf");
      if (proof && proof !== current?.csrf_token) throw stale();
      if (current && !proof)
        request.headers.set("x-owlspace-csrf", current.csrf_token);
    }
    return request;
  },
  async onResponse({ request, response }) {
    const check = requests.get(request);
    check?.();
    if (response.status === 401 && active) {
      // Recheck a rejected password change without ending a valid session.
      if (
        new URL(request.url).pathname === "/api/browser/auth/change-password"
      ) {
        if (await readSession()) return response;
      }
      clearIdentity();
      throw stale();
    }
    if (response.status === 403 && request.headers.has("x-owlspace-csrf")) {
      // Refresh session proof for the user's next attempt. A write is never replayed.
      await readSession().catch(() => {});
      check?.();
    }
    return response;
  },
} satisfies Middleware);

export function useSession() {
  const current = useIdentityEpoch();
  const query = useQuery({
    queryKey: accountKey("session", "current", { epoch: current }),
    queryFn: readSession,
    staleTime: 0,
  });
  const account = query.data?.account_id;
  const csrf = query.data?.csrf_token;
  const renewable = query.data?.idle_renewal_available;
  useEffect(() => {
    if (!renewable || !account || !csrf || current !== identityEpoch()) return;
    const proof = sessionProof(account);
    const activity = watchSessionActivity(async (signal) => {
      if (signingOut === current) return;
      const { response } = await raw.POST("/api/browser/auth/session/renew", {
        headers: proof(),
        signal,
      });
      // Fetch can settle late while a logout or account change is in progress.
      // Renewal carries no identity data. Re-read authority on a current 401 only.
      if (signal.aborted || signingOut === current) return;
      proof();
      if (response.status === 401) await revalidateSession();
      return renewalDelay(response);
    });
    abortIdleRenewal = activity.abort;
    const unsubscribe = onIdentityCleared(activity.dispose);
    return () => {
      unsubscribe();
      if (abortIdleRenewal === activity.abort) abortIdleRenewal = undefined;
      activity.dispose();
    };
  }, [account, csrf, current, renewable]);
  return query;
}

const owlAuthConfigQuery = queryOptions({
  queryKey: accountKey("owlauth-config", "config"),
  initialData: readOwlAuthConfig,
  initialDataUpdatedAt: 0,
  queryFn: async ({ signal }) => {
    const config = required(
      await api.GET("/api/browser/auth/owlauth/config", { signal }),
    );
    if (!signal.aborted) cacheOwlAuthConfig(config);
    return config;
  },
});

export function useOwlAuthConfig(enabled: boolean) {
  return useQuery({ ...owlAuthConfigQuery, enabled });
}

export function useCapabilities(authenticated: boolean | undefined) {
  const current = useIdentityEpoch();
  return useQuery({
    queryKey: accountKey("capabilities", "discovery", {
      epoch: current,
      authenticated,
    }),
    // Deployment extensions can depend on the caller. Wait for a known session, including null.
    enabled: authenticated !== undefined,
    // Authenticated capabilities arrive embedded in /api/browser/auth/session and refresh on session revalidation.
    staleTime: authenticated ? Infinity : 15_000,
    queryFn: async ({ signal }) => {
      const capabilities = required(
        await api.GET("/api/browser/capabilities", { signal }),
      );
      if (capabilities.auth_owlauth && !signal.aborted)
        void queryClient.prefetchQuery(owlAuthConfigQuery);
      return capabilities;
    },
  });
}

export function markSetupComplete(status: number) {
  return completeSetup(queryClient, status);
}

export function useSetup() {
  return useQuery({
    queryKey: setupQueryKey,
    queryFn: async ({ signal }) => {
      const { response } = await api.GET("/api/browser/setup", { signal });
      if (response.status === 404) return false;
      ensureOk(response);
      return response.status === 204;
    },
  });
}
