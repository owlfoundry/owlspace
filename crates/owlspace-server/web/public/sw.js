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
    self.registration.showNotification("OwlSpace", {
      body: "You have a new update. Open your inbox to see it.",
      tag,
    }),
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
