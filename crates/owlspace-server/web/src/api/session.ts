import { ValidationError } from "../i18n/validation-error.ts";
import { QueryClient, useQuery } from "@tanstack/react-query";
import type { Middleware } from "openapi-fetch";
import { useSyncExternalStore } from "react";

import type { components } from "../generated/browser-api";

import { createBrowserClient } from "./client";
import {
  clearRuntimeAuthorityCache,
  runtimeAuthorityFingerprint,
} from "./runtime-authority";

export type Schema<T extends keyof components["schemas"]> =
  components["schemas"][T];

export const basePath = new URL(document.baseURI).pathname;
export const appUrl = (path: string) =>
  new URL(`${basePath}${path.replace(/^\//, "")}`, location.origin).href;

const raw = createBrowserClient();
export const api = createBrowserClient();
export const queryClient = new QueryClient({
  defaultOptions: { queries: { retry: false, staleTime: 15_000 } },
});

let epoch = 0;
let active: Schema<"SessionContext"> | null = null;
let authorityFingerprint: string | undefined;
let pending:
  | { task: Promise<Schema<"SessionContext"> | null>; abort: AbortController }
  | undefined;
const subscribers = new Set<() => void>();
const subscribe = (notify: () => void) => {
  subscribers.add(notify);
  return () => subscribers.delete(notify);
};
const snapshot = () => epoch;
export const useSessionEpoch = () => useSyncExternalStore(subscribe, snapshot);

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

const requests = new WeakMap<Request, number>();
const mutations = new Set(["POST", "PUT", "PATCH", "DELETE"]);
const stale = () => new DOMException("The session changed", "AbortError");

// A browser permission operation can outlive the account that initiated it.
export function sessionProof(account: string) {
  const start = epoch;
  const token = active?.csrf_token;
  return () => {
    if (
      !token ||
      start !== epoch ||
      active?.account_id !== account ||
      active.csrf_token !== token
    )
      throw stale();
    return { "x-owlspace-csrf": token };
  };
}

export function clearIdentity(broadcast = true) {
  epoch++;
  identityCleanups.forEach((cleanup) => cleanup());
  active = null;
  authorityFingerprint = undefined;
  pending?.abort.abort();
  pending = undefined;
  void queryClient.cancelQueries();
  queryClient.clear();
  void navigator.clearAppBadge?.().catch(() => {});
  if (broadcast) channel?.postMessage("session-changed");
  subscribers.forEach((notify) => notify());
}
channel?.addEventListener("message", (event: MessageEvent<unknown>) => {
  if (event.data === "session-changed") clearIdentity(false);
});
window.addEventListener("pageshow", (event) => {
  if (event.persisted) clearIdentity(false);
});

export class ApiError extends Error {
  constructor(readonly status: number) {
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
  }
}

export function ensureOk(response: Response) {
  if (!response.ok) throw new ApiError(response.status);
}

export function required<T>(result: { data?: T; response: Response }): T {
  ensureOk(result.response);
  if (result.data === undefined)
    throw new ValidationError("validation.emptyResponse");
  return result.data;
}

function readSession() {
  if (pending) return pending.task;
  const start = epoch;
  const abort = new AbortController();
  const task = raw
    .GET("/api/browser/auth/session", { signal: abort.signal })
    .then((result) => {
      if (start !== epoch) throw stale();
      const current = result.response.status === 401 ? null : required(result);
      if (
        active &&
        (active.account_id !== current?.account_id ||
          active.csrf_token !== current.csrf_token)
      ) {
        clearIdentity(false);
        throw stale();
      }
      const fingerprint = current
        ? runtimeAuthorityFingerprint(current)
        : undefined;
      const authorityChanged =
        authorityFingerprint !== undefined &&
        authorityFingerprint !== fingerprint;
      active = current;
      authorityFingerprint = fingerprint;
      if (authorityChanged) {
        // Remount permission-dependent views with the new session before an old
        // dialog or observer can reuse a permission from the previous session.
        epoch++;
        pending = undefined;
        queryClient.setQueryData(["session", epoch], current);
        clearRuntimeAuthorityCache(queryClient);
        subscribers.forEach((notify) => notify());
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
  const start = epoch;
  const current = await readSession();
  if (start === epoch) queryClient.setQueryData(["session", start], current);
  return current;
}

export async function reloadSession() {
  await queryClient.invalidateQueries({ queryKey: ["session"] });
}

api.use({
  async onRequest({ request }) {
    const start = epoch;
    requests.set(request, start);
    if (mutations.has(request.method)) {
      const current = active ?? (await readSession());
      if (start !== epoch) throw stale();
      const proof = request.headers.get("x-owlspace-csrf");
      if (proof && proof !== current?.csrf_token) throw stale();
      if (current && !proof)
        request.headers.set("x-owlspace-csrf", current.csrf_token);
    }
    return request;
  },
  async onResponse({ request, response }) {
    const start = requests.get(request);
    if (start !== epoch) throw stale();
    if (response.status === 401 && active) {
      // A rejected password and an expired session both use 401.
      if (
        new URL(request.url).pathname === "/api/browser/auth/confirm-password"
      ) {
        const current = await readSession();
        if (current) return response;
      }
      clearIdentity();
      throw stale();
    }
    if (response.status === 403 && request.headers.has("x-owlspace-csrf")) {
      // Refresh session proof for the user's next attempt. A write is never replayed.
      await readSession().catch(() => {});
      if (start !== epoch) throw stale();
    }
    return response;
  },
} satisfies Middleware);

export function useSession() {
  const current = useSessionEpoch();
  return useQuery({
    queryKey: ["session", current],
    queryFn: readSession,
    staleTime: 0,
  });
}

export function useCapabilities(authenticated: boolean) {
  const current = useSessionEpoch();
  return useQuery({
    queryKey: ["capabilities", current, authenticated],
    queryFn: async ({ signal }) =>
      required(await api.GET("/api/browser/capabilities", { signal })),
  });
}

export function useSetup() {
  return useQuery({
    queryKey: ["setup"],
    queryFn: async ({ signal }) => {
      const { response } = await api.GET("/api/browser/setup", { signal });
      if (response.status === 404) return false;
      ensureOk(response);
      return response.status === 204;
    },
  });
}
