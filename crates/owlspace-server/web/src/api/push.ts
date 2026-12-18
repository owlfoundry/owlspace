import { requestPushPermission } from "./push-permission";
import { ValidationError } from "../i18n/validation-error.ts";
import { useEffect } from "react";
import {
  api,
  appUrl,
  basePath,
  ensureOk,
  onIdentityCleared,
  required,
  revalidateSession,
  sessionProof,
} from "./session";
import type { Scope } from "./workspace";

const subscriptionsApi = "/api/browser/push-subscriptions";
const bindingKey = `owlspace.push:${basePath}`;
type Binding = { account: string; fingerprint: string; id: string };
function localBinding(): Binding | null {
  try {
    return JSON.parse(
      localStorage.getItem(bindingKey) ?? "null",
    ) as Binding | null;
  } catch {
    return null;
  }
}
export const pushSupported = () =>
  "serviceWorker" in navigator && "PushManager" in window;
async function registration() {
  return navigator.serviceWorker.register(appUrl("sw.js"), { scope: basePath });
}
async function fingerprint(endpoint: string) {
  const hash = await crypto.subtle.digest(
    "SHA-256",
    new TextEncoder().encode(endpoint),
  );
  return Array.from(new Uint8Array(hash), (byte) =>
    byte.toString(16).padStart(2, "0"),
  ).join("");
}
export async function hasPush(account: string) {
  const binding = localBinding();
  if (!binding || binding.account !== account) return false;
  const reg = await navigator.serviceWorker.getRegistration(appUrl(""));
  const subscription = await reg?.pushManager.getSubscription();
  if (
    !subscription ||
    (await fingerprint(subscription.endpoint)) !== binding.fingerprint
  )
    return false;
  const result = required(await api.GET(subscriptionsApi));
  return result.subscriptions.some(({ id }) => id === binding.id);
}
export async function changePush(
  account: string,
  key: string,
  enabled: boolean,
) {
  const proof = sessionProof(account);
  proof();
  if (enabled) {
    // Run the permission prompt in the click task, before any SW or API await.
    await requestPushPermission();
    proof();
  }
  await registration();
  const reg = await navigator.serviceWorker.ready;
  const previous = await reg.pushManager.getSubscription();
  proof();
  const binding = localBinding();
  if (!enabled) {
    if (binding?.account === account) {
      const matching =
        previous &&
        (await fingerprint(previous.endpoint)) === binding.fingerprint;
      ensureOk(
        (
          await api.DELETE(subscriptionsApi, {
            headers: proof(),
            body: { id: binding.id },
          })
        ).response,
      );
      proof();
      if (localBinding()?.id !== binding.id) return;
      localStorage.removeItem(bindingKey);
      if (matching) await previous.unsubscribe();
    }
    return;
  }
  if (await hasPush(account)) return;
  proof();
  // Never rebind a browser subscription to another session/account: rotate its
  // endpoint and keys so a queued prior delivery cannot match the new binding.
  if (previous) await previous.unsubscribe();
  proof();
  const bytes = Uint8Array.from(
    atob(key.replaceAll("-", "+").replaceAll("_", "/")),
    (ch) => ch.charCodeAt(0),
  );
  const subscription = await reg.pushManager.subscribe({
    userVisibleOnly: true,
    applicationServerKey: bytes,
  });
  const { keys } = subscription.toJSON();
  try {
    if (!keys?.auth || !keys.p256dh)
      throw new ValidationError("validation.pushKeys");
    const endpointHash = await fingerprint(subscription.endpoint);
    const { id } = required(
      await api.PUT(subscriptionsApi, {
        headers: proof(),
        body: {
          endpoint: subscription.endpoint,
          keys: { auth: keys.auth, p256dh: keys.p256dh },
        },
      }),
    );
    proof();
    localStorage.setItem(
      bindingKey,
      JSON.stringify({ account, fingerprint: endpointHash, id }),
    );
  } catch (error) {
    // A now-stale operation must not undo a newer account's browser choice.
    proof();
    await subscription.unsubscribe().catch(() => {});
    throw error;
  }
}

export function useForegroundInbox(
  account: string,
  { org, workspace }: Scope,
  refresh: () => Promise<void>,
) {
  useEffect(() => {
    if (!account || !pushSupported()) return;
    let active = true;
    const unsubscribe = onIdentityCleared(() => {
      active = false;
    });
    const onMessage = async (event: MessageEvent<unknown>) => {
      const port = event.ports[0];
      if (
        !port ||
        event.source !== navigator.serviceWorker.controller ||
        event.data !== "owlspace:refresh-inbox"
      )
        return;
      try {
        if (
          !active ||
          !document.hasFocus() ||
          document.visibilityState !== "visible"
        )
          return;
        const [session, subscribed] = await Promise.all([
          revalidateSession(),
          hasPush(account),
        ]);
        if (!active || session?.account_id !== account || !subscribed) return;
        // Push discloses no Workspace. Only suppress when the current Inbox
        // covers the sole possible source; otherwise show the generic reminder.
        const scopes = session.organizations.flatMap((organization) =>
          organization.workspaces.map((entry) => ({
            org: organization.organization_id,
            workspace: entry.workspace_id,
          })),
        );
        if (
          scopes.length !== 1 ||
          scopes[0]?.org !== org ||
          scopes[0].workspace !== workspace
        )
          return;
        await refresh();
        if (
          active &&
          document.hasFocus() &&
          document.visibilityState === "visible"
        )
          port.postMessage("refreshed");
      } catch {
        /* Without client confirmation the worker shows the reminder. */
      } finally {
        port.close();
      }
    };
    navigator.serviceWorker.addEventListener("message", onMessage);
    return () => {
      unsubscribe();
      active = false;
      navigator.serviceWorker.removeEventListener("message", onMessage);
    };
  }, [account, org, workspace, refresh]);
}
