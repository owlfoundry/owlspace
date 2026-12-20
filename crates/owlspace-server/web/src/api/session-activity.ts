import { PageLifecycle } from "./page-lifecycle.ts";

const defaultIntervalMs = 5 * 60_000;

export function renewalDelay(response: Response) {
  if (response.status >= 500) throw new Error("Session renewal unavailable");
  const wait = response.headers.get("x-owlspace-renew-after-ms");
  if (response.status === 204 && wait !== null && /^\d{1,6}$/.test(wait)) {
    return Number(wait);
  }
}

// Only a foreground entry or a trusted user action can start renewal. Transport
// recovery and elapsed time alone never do. No trailing timer is needed.
export function watchSessionActivity(
  renew: (_signal: AbortSignal) => Promise<number | void>,
  host = window,
  now = Date.now,
) {
  const lifecycle = new PageLifecycle(() => {}, host, now);
  const document = host.document;
  const pageEvents = ["focus", "pageshow"];
  const documentEvents = ["pointerdown", "keydown", "wheel"];
  let last = -Infinity;
  let interval = defaultIntervalMs;
  let pending: AbortController | undefined;
  function activity(event?: Event) {
    if (
      event?.isTrusted === false ||
      lifecycle.phase !== "active" ||
      !document.hasFocus() ||
      pending
    )
      return;
    const time = now();
    const elapsed = time - last;
    if (elapsed >= 0 && elapsed < interval) return;
    last = time;
    const controller = new AbortController();
    pending = controller;
    void renew(controller.signal)
      .then((hint) => {
        interval = Math.min(hint ?? defaultIntervalMs, defaultIntervalMs);
      })
      .catch(() => {
        // A network failure provides no pacing hint for the next action.
        interval = Math.min(interval, 1000);
      })
      .finally(() => {
        pending = undefined;
      });
  }
  for (const event of pageEvents) host.addEventListener(event, activity);
  document.addEventListener("visibilitychange", activity);
  for (const event of documentEvents)
    document.addEventListener(event, activity, {
      capture: true,
      passive: true,
    });
  activity();
  return {
    abort: () => pending?.abort(),
    dispose() {
      pending?.abort();
      lifecycle.dispose();
      for (const event of pageEvents) host.removeEventListener(event, activity);
      document.removeEventListener("visibilitychange", activity);
      for (const event of documentEvents)
        document.removeEventListener(event, activity, { capture: true });
    },
  };
}
