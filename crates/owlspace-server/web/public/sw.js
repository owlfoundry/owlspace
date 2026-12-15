self.addEventListener("activate", (event) => {
  event.waitUntil(self.clients.claim());
});

function notificationLocale(locale) {
  return new Promise((resolve, reject) => {
    const open = self.indexedDB.open("owlspace-preferences", 1);
    open.onupgradeneeded = () =>
      open.result.createObjectStore("notification-locale");
    open.onerror = () => reject(open.error);
    open.onsuccess = () => {
      const db = open.result;
      const transaction = db.transaction(
        "notification-locale",
        locale ? "readwrite" : "readonly",
      );
      const store = transaction.objectStore("notification-locale");
      const scope = self.registration.scope;
      const request =
        locale === "system"
          ? store.delete(scope)
          : locale
            ? store.put(locale, scope)
            : store.get(scope);
      transaction.oncomplete = () => {
        db.close();
        resolve(request.result);
      };
      transaction.onabort = () => {
        db.close();
        reject(transaction.error);
      };
    };
  });
}

self.addEventListener("message", (event) => {
  const locale = event.data?.locale;
  if (
    event.data?.type === "owlspace:notification-locale" &&
    (locale === "en" || locale === "zh" || locale === "system") &&
    event.source?.url?.startsWith(self.registration.scope)
  ) {
    event.waitUntil(notificationLocale(locale).catch(() => {}));
  }
});

function systemLocale() {
  const languages = self.navigator.languages ?? [self.navigator.language];
  for (const language of languages) {
    if (/^en(?:-|$)/i.test(language)) return "en";
    if (/^zh(?:$|-(?:hans|cn|sg)(?:-|$))/i.test(language)) return "zh";
  }
  return "en";
}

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
      const locale =
        (await notificationLocale().catch(() => null)) ?? systemLocale();
      await self.registration.showNotification("OwlSpace", {
        body:
          locale === "zh"
            ? "你有一条新动态。打开收件箱查看。"
            : "You have a new update. Open your inbox to see it.",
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
