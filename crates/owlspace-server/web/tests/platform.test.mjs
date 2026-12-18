import assert from "node:assert/strict";
import { test } from "node:test";
import { URL } from "node:url";
import {
  titlebarLayout,
  isAppleMobile,
  isMacDesktop,
  usesCommandKey,
} from "../src/platform/platform.ts";
import { appHistory, observeHistory } from "../src/platform/desktop-history.ts";
import { captureInstall } from "../src/platform/install-state.ts";
import { fitVisualViewport } from "../src/platform/visual-viewport.ts";
import { bindSwipeDismiss } from "../src/platform/swipe-dismiss.ts";
import { requestPushPermission } from "../src/api/push-permission.ts";

const { Event, EventTarget } = globalThis;

const device = (platform, maxTouchPoints = 0, userAgent = "") => ({
  platform,
  maxTouchPoints,
  userAgent,
});

test("only visible overlay arranges native chrome, including iPadOS platform impersonation", () => {
  const mac = device("MacIntel");
  const ipad = device("MacIntel", 5);
  assert.equal(isMacDesktop(mac), true);
  assert.equal(isMacDesktop(ipad), false);
  assert.equal(isAppleMobile(ipad), true);
  assert.equal(isAppleMobile(device("", 1, "iPhone")), true);
  assert.equal(usesCommandKey(device("", 0, "Macintosh")), true);
  assert.equal(titlebarLayout(false, 1200, true, mac), undefined);
  assert.equal(titlebarLayout(true, 240, true, mac), "integrated");
  assert.equal(titlebarLayout(true, 239, true, mac), "standalone");
  assert.equal(titlebarLayout(true, 800, false, mac), "standalone");
  for (const other of [ipad, device("Win32"), device("Linux x86_64")])
    assert.equal(titlebarLayout(true, 800, true, other), "standalone");
});

test("history inspects adjacent same-document entries and tracks forward only within the fallback session", () => {
  const location = new URL("https://example.test/app/");
  const makeEntry = (index, path) => ({
    index,
    url: new URL(path, location).href,
    sameDocument: true,
  });
  const entries = [
    makeEntry(0, "/outside"),
    makeEntry(1, "/app/boards"),
    makeEntry(2, "/app/account"),
  ];
  const navigation = {
    currentEntry: entries[1],
    entries: () => entries,
    canGoBack: true,
    canGoForward: true,
  };
  const host = {
    location,
    history: { state: { idx: 1 }, length: 500 },
    navigation,
  };
  assert.deepEqual(appHistory("/app/", host), {
    back: false,
    forward: true,
    navigation,
  });
  delete host.navigation;
  assert.deepEqual(appHistory("/app/", host), { back: true, forward: false });
  observeHistory("PUSH", { idx: 2 });
  assert.deepEqual(appHistory("/app/", host), { back: true, forward: true });
  observeHistory("PUSH", { idx: 1 });
  assert.equal(appHistory("/app/", host).forward, false);
});

test("install prompt is explicit and single-use; appinstalled alone confirms installation", async () => {
  const host = new EventTarget();
  const captured = captureInstall(host);
  let resolve;
  let prompt = 0;
  const event = Object.assign(
    new Event("beforeinstallprompt", { cancelable: true }),
    {
      prompt() {
        prompt++;
        return new Promise((done) => {
          resolve = done;
        });
      },
    },
  );
  host.dispatchEvent(event);
  assert.equal(event.defaultPrevented, true);
  assert.equal(captured.snapshot(), "available");
  const choice = captured.install();
  await captured.install();
  assert.equal(prompt, 1);
  assert.equal(captured.snapshot(), "prompting");
  resolve({ outcome: "accepted" });
  await choice;
  assert.equal(captured.snapshot(), "manual");
  await captured.install();
  assert.equal(prompt, 1);
  host.dispatchEvent(new Event("appinstalled"));
  assert.equal(captured.snapshot(), "installed");
  captured.dispose();
});

test("normal-scale touch viewport follows offsets and detects resizes-content without double subtraction", () => {
  const host = Object.assign(new EventTarget(), {
    innerWidth: 375,
    innerHeight: 568,
    navigator: device("Linux"),
    visualViewport: Object.assign(new EventTarget(), {
      scale: 1,
      height: 568,
      offsetTop: 0,
    }),
  });
  const media = new Map();
  const frames = new Map();
  let index = 0;
  Object.assign(host, {
    matchMedia(query) {
      if (!media.has(query))
        media.set(
          query,
          Object.assign(new EventTarget(), {
            matches: query.includes("coarse"),
          }),
        );
      return media.get(query);
    },
    requestAnimationFrame(callback) {
      frames.set(++index, callback);
      return index;
    },
    cancelAnimationFrame(key) {
      frames.delete(key);
    },
  });
  const attributes = new Set();
  const styles = new Map();
  const doc = new EventTarget();
  const root = {
    ownerDocument: doc,
    style: {
      setProperty: styles.set.bind(styles),
      removeProperty: styles.delete.bind(styles),
    },
    toggleAttribute(key, on) {
      if (on) attributes.add(key);
      else attributes.delete(key);
    },
    removeAttribute: attributes.delete.bind(attributes),
  };
  const cleanup = fitVisualViewport(root, host);
  assert.equal(styles.get("--visible-height"), "568px");
  doc.activeElement = { closest: () => ({}) };
  host.innerHeight = host.visualViewport.height = 320;
  host.visualViewport.offsetTop = 12;
  host.visualViewport.dispatchEvent(new Event("resize"));
  host.visualViewport.dispatchEvent(new Event("scroll"));
  host.dispatchEvent(new Event("resize"));
  assert.equal(frames.size, 1);
  const flush = () => {
    const pending = [...frames.values()];
    frames.clear();
    pending.forEach((callback) => callback());
  };
  flush();
  assert.equal(styles.get("--visible-height"), "320px");
  assert.equal(styles.get("--visible-top"), "12px");
  assert.ok(attributes.has("data-keyboard-open"));
  host.visualViewport.scale = 1.2;
  host.visualViewport.dispatchEvent(new Event("resize"));
  flush();
  assert.equal(styles.size, 0);
  assert.equal(attributes.size, 0);
  host.visualViewport.scale = 1;
  host.innerWidth = 960;
  host.dispatchEvent(new Event("resize"));
  flush();
  assert.equal(styles.size, 0);
  host.innerWidth = 375;
  host.dispatchEvent(new Event("resize"));
  flush();
  cleanup();
  assert.equal(styles.size, 0);
});

test("swipe direction, animation completion, exemption, pointer cancellation and reduced motion", () => {
  class MockElement extends EventTarget {
    parentElement = null;
    clientWidth = 120;
    scrollWidth = 120;
    closest = () => null;
  }
  const restore = globalThis.Element;
  globalThis.Element = MockElement;
  try {
    for (const direction of ["ltr", "rtl"]) {
      const style = {
        removeProperty(name) {
          delete this[name];
        },
      };
      let reduced = false;
      let closed = 0;
      const timers = new Map();
      const host = Object.assign(new EventTarget(), {
        matchMedia: () => ({
          get matches() {
            return reduced;
          },
        }),
        performance: { now: () => 2000 },
        getComputedStyle: (element) => ({
          direction,
          overflowX: element.overflowX,
        }),
        setTimeout(callback, delay) {
          assert.equal(delay, 180);
          timers.set(1, callback);
          return 1;
        },
        clearTimeout: (key) => timers.delete(key),
      });
      let capture = false;
      const dialog = Object.assign(new MockElement(), {
        style,
        ownerDocument: { defaultView: host },
        contains: (target) => target.parentElement === dialog,
        getBoundingClientRect: () => ({ width: 300 }),
        hasPointerCapture: () => capture,
        setPointerCapture: () => {
          capture = true;
        },
        releasePointerCapture: () => {
          capture = false;
        },
      });
      const target = Object.assign(new MockElement(), {
        parentElement: dialog,
      });
      const cleanup = bindSwipeDismiss(dialog, () => closed++);
      const x = direction === "rtl" ? 150 : -150;
      const pointer = (name, clientX, extra = {}) => {
        const event = Object.assign(new Event(name), {
          pointerId: 1,
          pointerType: "touch",
          isPrimary: true,
          clientX,
          clientY: 10,
          ...extra,
        });
        Object.defineProperty(event, "target", { value: target });
        host.dispatchEvent(event);
      };
      function end() {
        dialog.dispatchEvent(
          Object.assign(new Event("transitionend"), {
            propertyName: "translate",
          }),
        );
      }
      target.scrollWidth = 500;
      target.overflowX = "auto";
      pointer("pointerdown", 0);
      pointer("pointermove", x);
      assert.equal(style.translate, undefined);
      target.scrollWidth = 120;
      pointer("pointerdown", 0);
      pointer("pointermove", x);
      assert.equal(style.translate, `${x}px 0`);
      pointer("pointercancel", x);
      end();
      assert.equal(closed, 0);
      assert.equal(style.translate, undefined);
      pointer("pointerdown", 0);
      pointer("pointermove", x);
      // Capture transfer from a child emits a bubbling lostpointercapture for the
      // same pointerId; only dialog's own capture loss cancels the swipe.
      const childLost = Object.assign(new Event("lostpointercapture"), {
        pointerId: 1,
      });
      Object.defineProperty(childLost, "target", { value: target });
      dialog.dispatchEvent(childLost);
      host.dispatchEvent(childLost);
      pointer("pointerup", x);
      assert.equal(closed, 0);
      const trailing = Object.assign(new Event("click", { cancelable: true }), {
        detail: 1,
        pointerType: "touch",
      });
      dialog.dispatchEvent(trailing);
      assert.ok(trailing.defaultPrevented);
      end();
      end();
      assert.equal(closed, 1);
      assert.equal(timers.size, 0);
      reduced = true;
      pointer("pointerdown", 0);
      pointer("pointermove", x);
      pointer("pointerup", x);
      assert.equal(closed, 2);
      assert.equal(style.translate, undefined);
      cleanup();
    }
  } finally {
    if (restore) globalThis.Element = restore;
    else delete globalThis.Element;
  }
});

test("push permission requests synchronously and declines before follow-up work", async () => {
  const restore = globalThis.Notification;
  let resolve;
  let requested = 0;
  globalThis.Notification = {
    permission: "default",
    requestPermission() {
      requested++;
      return new Promise((done) => {
        resolve = done;
      });
    },
  };
  try {
    const permission = requestPushPermission();
    assert.equal(requested, 1);
    resolve("denied");
    await assert.rejects(permission, { key: "validation.pushPermission" });
    globalThis.Notification.permission = "granted";
    await requestPushPermission();
    assert.equal(requested, 1);
  } finally {
    if (restore) globalThis.Notification = restore;
    else delete globalThis.Notification;
  }
});
