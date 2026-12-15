// A preload failure can happen while an editor is open. Keep the current
// document alive: there is no automatic reload path, even for repeated events.
export function createChunkRecovery(target: EventTarget) {
  let failed = false;
  const listeners = new Set<() => void>();
  const onError = () => {
    if (failed) return;
    failed = true;
    for (const notify of listeners) notify();
  };
  return {
    listen: () => {
      target.addEventListener("vite:preloadError", onError);
      return () => target.removeEventListener("vite:preloadError", onError);
    },
    snapshot: () => failed,
    subscribe(notify: () => void) {
      listeners.add(notify);
      return () => {
        listeners.delete(notify);
      };
    },
  };
}
