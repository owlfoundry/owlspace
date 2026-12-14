self.addEventListener("activate", (event) => {
  event.waitUntil(self.clients.claim());
});

async function confirmedRefresh() {
  const windows = await self.clients.matchAll({ type: "window" });
  const focused = windows.find(
    (window) => window.focused && window.visibilityState === "visible",
  );
  if (!focused) return false;
  return new Promise((resolve) => {
    const channel = new self.MessageChannel();
    const finish = (result) => {
      self.clearTimeout(timer);
      channel.port1.close();
      resolve(result);
    };
    const timer = self.setTimeout(() => finish(false), 250);
    channel.port1.onmessage = (event) => finish(event.data === "refreshed");
    focused.postMessage("owlspace:refresh-inbox", [channel.port2]);
  });
}

self.addEventListener("push", (event) => {
  let tag = "owlspace-inbox-reminder";
  try {
    const candidate = event.data?.json()?.tag;
    if (typeof candidate === "string" && /^[0-9a-f]{64}$/.test(candidate)) {
      tag = candidate;
    }
  } catch {
    // Malformed payloads still produce the generic reminder.
  }
  event.waitUntil(
    (async () => {
      if (
        tag !== "owlspace-inbox-reminder" &&
        (await confirmedRefresh().catch(() => false))
      )
        return;
      await self.registration.showNotification("OwlSpace", {
        body: "You have a new update. Open your inbox to see it.",
        tag,
      });
    })(),
  );
});

self.addEventListener("notificationclick", (event) => {
  event.notification.close();
  event.waitUntil(
    (async () => {
      const scope = self.registration.scope;
      const inbox = new URL("inbox", scope).href;
      const windows = await self.clients.matchAll({
        type: "window",
        includeUncontrolled: true,
      });
      const window = windows.find((window) => window.url.startsWith(scope));
      if (window) {
        await window.focus();
        if (window.url !== inbox) await window.navigate(inbox);
      } else {
        await self.clients.openWindow(inbox);
      }
    })(),
  );
});
