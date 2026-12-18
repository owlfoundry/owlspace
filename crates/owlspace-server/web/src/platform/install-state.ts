type InstallPrompt = Event & { prompt(): Promise<unknown> };
export type InstallStatus = "manual" | "available" | "prompting" | "installed";

export function captureInstall(host = window) {
  let prompt: InstallPrompt | undefined;
  let status: InstallStatus = "manual";
  const listeners = new Set<() => void>();
  function setStatus(next: InstallStatus) {
    status = next;
    for (const listener of listeners) listener();
  }
  function beforeInstall(event: Event) {
    event.preventDefault();
    if (status === "installed" || status === "prompting") return;
    prompt = event as InstallPrompt;
    setStatus("available");
  }
  function installed() {
    prompt = undefined;
    setStatus("installed");
  }
  host.addEventListener("beforeinstallprompt", beforeInstall);
  host.addEventListener("appinstalled", installed);
  return {
    snapshot: () => status,
    subscribe(listener: () => void) {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
    async install() {
      const current = prompt;
      if (!current) return;
      prompt = undefined;
      setStatus("prompting");
      try {
        await current.prompt();
      } catch {
        // The manual instructions remain available if the browser refuses.
      } finally {
        if (status === "prompting") setStatus("manual");
      }
    },
    dispose() {
      host.removeEventListener("beforeinstallprompt", beforeInstall);
      host.removeEventListener("appinstalled", installed);
    },
  };
}
