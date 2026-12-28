import assert from "node:assert/strict";
import { test } from "node:test";
import { QueryObserver } from "@tanstack/react-query";
import { act, createElement } from "react";
import { lifecycleHarness } from "./lifecycle-harness.mjs";

const path = { org: "design", workspace: "studio", channel: "general" };
const session = {
  account_id: "alex",
  csrf_token: "local-test",
  organizations: [],
};

test("the cursor waits for a fresh, visible tail and replaces a pre-write sidebar read", async (t) => {
  let nextFrame = 0;
  const frames = new Map();
  let onComplete;
  const navigator = { onLine: true };
  const { vite, root } = await lifecycleHarness(t, {
    navigator,
    fetch: async () => globalThis.Response.json(session),
    requestAnimationFrame(check) {
      frames.set(++nextFrame, check);
      return nextFrame;
    },
    cancelAnimationFrame(frame) {
      frames.delete(frame);
    },
    ResizeObserver: class {
      observe() {}
      disconnect() {}
    },
    MutationObserver: class {
      constructor(callback) {
        this.callback = callback;
      }
      observe(_message, options) {
        assert.deepEqual(options.attributeFilter, [
          "data-message-body-complete",
        ]);
        onComplete = this.callback;
      }
      disconnect() {
        onComplete = undefined;
      }
    },
  });
  let focused = true;
  let messageBottom = 90;
  const visibility = new globalThis.EventTarget();
  const focus = new globalThis.EventTarget();
  const message = {
    id: "message-tail",
    dataset: {},
    getBoundingClientRect: () => ({ bottom: messageBottom }),
  };
  Object.assign(globalThis.document, {
    addEventListener: visibility.addEventListener.bind(visibility),
    removeEventListener: visibility.removeEventListener.bind(visibility),
    visibilityState: "visible",
    hasFocus: () => focused,
    getElementById: (id) => (id === message.id ? message : null),
    querySelector: () => null,
  });
  Object.assign(globalThis.window, {
    addEventListener: focus.addEventListener.bind(focus),
    removeEventListener: focus.removeEventListener.bind(focus),
  });
  const scroller = Object.assign(new globalThis.EventTarget(), {
    contains: (node) => node === message,
    getBoundingClientRect: () => ({ top: 0, bottom: 100 }),
  });
  const viewport = { current: scroller };
  const { api, queryClient, revalidateSession } = await vite.ssrLoadModule(
    "/src/api/session.ts",
  );
  const { channelsOptions } = await vite.ssrLoadModule(
    "/src/api/discussions.ts",
  );
  const { useReadCursor } = await vite.ssrLoadModule(
    "/src/pages/discussions/useReadCursor.ts",
  );
  await revalidateSession();
  const requests = [];
  t.mock.method(api, "PUT", async (route, { params, body, headers }) => {
    requests.push([route, params.path, body, headers]);
    return {
      response: new globalThis.Response(),
      data: { last_read_message_seq: body.last_read_message_seq },
    };
  });
  const list = channelsOptions(path).queryKey;
  const cachedUnread = [{ id: "general", has_unread: true }];
  queryClient.setQueryData(list, cachedUnread);
  const staleSidebar = Promise.withResolvers();
  const sidebarAttempts = [];
  const sidebar = new QueryObserver(queryClient, {
    queryKey: list,
    staleTime: Infinity,
    queryFn: ({ signal }) => {
      sidebarAttempts.push(signal);
      return sidebarAttempts.length === 1
        ? staleSidebar.promise
        : Promise.resolve([{ id: "general", has_unread: false }]);
    },
  });
  const stop = sidebar.subscribe(() => {});
  void sidebar.refetch();
  const errors = [];
  function Probe(props) {
    useReadCursor({
      path,
      account: "alex",
      viewport,
      onError: (error) => errors.push(error),
      ...props,
    });
    return null;
  }
  const freshRequests = [];
  let preFocus = true;
  const refreshTail = async (options) => {
    freshRequests.push(options);
    const requestedAt = preFocus ? 0 : globalThis.performance.now();
    preFocus = false;
    return { data: { requestedAt }, error: null };
  };
  let props = {
    refreshTail,
    followLatest: true,
    refreshTime: 1,
    requestedAt: globalThis.performance.now(),
    interruptedAt: 0,
    candidate: { id: "tail", seq: 9 },
  };
  const update = async (next = {}) => {
    props = { ...props, ...next };
    await act(async () => root.render(createElement(Probe, props)));
    await flushFrame();
  };
  const flushFrame = () =>
    act(async () => {
      const pending = [...frames.values()];
      frames.clear();
      for (const check of pending) check();
    });
  try {
    globalThis.document.visibilityState = "hidden";
    focused = false;
    await update();
    globalThis.document.visibilityState = "visible";
    focused = true;
    visibility.dispatchEvent(new globalThis.Event("visibilitychange"));
    focus.dispatchEvent(new globalThis.Event("focus"));
    // The first response arrives after focus, but started in the background.
    await update({ refreshTime: 2 });
    assert.equal(requests.length, 0);
    assert.deepEqual(
      freshRequests,
      [{ cancelRefetch: false }, { cancelRefetch: false }],
      "focus joins a pending tail request, then reads again if it started before focus",
    );
    const fresh = globalThis.performance.now();
    await update({ requestedAt: fresh, refreshTime: 3, followLatest: false });
    assert.equal(requests.length, 0, "historical anchor is not a read");
    messageBottom = 140;
    await update({ followLatest: true });
    assert.equal(requests.length, 0, "message end is outside the scrollport");
    navigator.onLine = false;
    messageBottom = 95;
    scroller.dispatchEvent(new globalThis.Event("scroll"));
    await flushFrame();
    assert.equal(requests.length, 0, "offline reads are not queued as writes");
    navigator.onLine = true;
    focus.dispatchEvent(new globalThis.Event("online"));
    const reconnected = globalThis.performance.now();
    await update({ requestedAt: fresh, interruptedAt: reconnected });
    assert.equal(
      requests.length,
      0,
      "a pre-reconnection tail cannot be reused",
    );
    await update({ requestedAt: globalThis.performance.now(), refreshTime: 4 });
    assert.equal(
      requests.length,
      0,
      "a visible preview is not a completed read",
    );
    message.dataset.messageBodyComplete = "true";
    messageBottom = 140;
    onComplete();
    await flushFrame();
    assert.equal(
      requests.length,
      0,
      "the expanded body still extends past the viewport",
    );
    messageBottom = 95;
    scroller.dispatchEvent(new globalThis.Event("scroll"));
    await flushFrame();
    assert.deepEqual(requests, [
      [
        "/api/browser/organizations/{org}/workspaces/{workspace}/channels/{channel}/read-cursor",
        path,
        { last_read_message_seq: 9 },
        { "x-owlspace-csrf": "local-test" },
      ],
    ]);
    assert.equal(sidebarAttempts[0].aborted, true);
    staleSidebar.resolve(cachedUnread);
    await Promise.resolve();
    assert.deepEqual(queryClient.getQueryData(list), [
      { id: "general", has_unread: false },
    ]);
    await update({ refreshTime: 5 });
    assert.equal(requests.length, 1, "an acknowledged position is not resent");
    assert.deepEqual(errors, []);
  } finally {
    await act(async () => root.unmount());
    stop();
    queryClient.clear();
  }
});
