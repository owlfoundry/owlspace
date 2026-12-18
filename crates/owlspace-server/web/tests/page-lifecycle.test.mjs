import assert from "node:assert/strict";
import { test } from "node:test";
import { URL } from "node:url";
import { PageLifecycle } from "../src/api/page-lifecycle.ts";
import { startWorkspaceSocket } from "../src/api/workspace-socket.ts";

const { Event, EventTarget } = globalThis;

function page() {
  const host = Object.assign(new EventTarget(), {
    document: Object.assign(new EventTarget(), { visibilityState: "visible" }),
    navigator: { onLine: true },
    location: new URL("https://owlspace.test/app/boards"),
  });
  const modes = new Map();
  const timers = new Map();
  let clock = 0;
  let seq = 0;
  Object.assign(host, {
    matchMedia(query) {
      if (!modes.has(query))
        modes.set(query, Object.assign(new EventTarget(), { matches: false }));
      return modes.get(query);
    },
    setTimeout(callback, delay) {
      timers.set(++seq, { callback, time: clock + delay });
      return seq;
    },
    clearTimeout: (key) => timers.delete(key),
  });
  return {
    host,
    time: () => clock,
    timers,
    show(visible) {
      host.document.visibilityState = visible ? "visible" : "hidden";
      host.document.dispatchEvent(new Event("visibilitychange"));
    },
    advance(ms, suspended = false) {
      clock += ms;
      if (!suspended)
        for (const [key, timer] of timers)
          if (timer.time <= clock) {
            timers.delete(key);
            timer.callback();
          }
    },
  };
}

test("tabs grace survives brief hiding and parks on elapsed grace even when timers were suspended", () => {
  const { host, show, advance, time, timers } = page();
  const phases = [];
  const lifecycle = new PageLifecycle(
    (...change) => phases.push(change),
    host,
    time,
  );
  assert.equal(lifecycle.phase, "active");
  show(false);
  advance(14_999);
  show(true);
  assert.deepEqual(phases, [
    ["grace", false],
    ["active", false],
  ]);
  assert.equal(timers.size, 0);
  show(false);
  advance(15_000, true);
  show(true);
  assert.deepEqual(phases.slice(2), [
    ["grace", false],
    ["quiesced", false],
    ["active", true],
  ]);
  show(false);
  advance(15_000);
  assert.equal(lifecycle.phase, "quiesced");
  lifecycle.dispose();
  show(true);
  assert.equal(lifecycle.phase, "quiesced");
});

test("standalone parks on hide; overlapping pagehide, freeze and offline wait until recovery is possible", () => {
  const { host, show, time } = page();
  host.matchMedia("(display-mode: standalone)").matches = true;
  const phases = [];
  const lifecycle = new PageLifecycle(
    (...change) => phases.push(change),
    host,
    time,
  );
  show(false);
  host.dispatchEvent(new Event("pagehide"));
  host.document.dispatchEvent(new Event("freeze"));
  host.dispatchEvent(new Event("offline"));
  show(true);
  host.document.dispatchEvent(new Event("resume"));
  host.dispatchEvent(new Event("pageshow"));
  assert.deepEqual(phases, [["quiesced", false]]);
  host.dispatchEvent(new Event("online"));
  assert.deepEqual(phases, [
    ["quiesced", false],
    ["active", true],
  ]);
  lifecycle.dispose();
});

async function tick() {
  for (let i = 0; i < 8; i++) await Promise.resolve();
}

function transport(host) {
  const sockets = [];
  const calls = [];
  const waiting = [];
  const start = (scope) =>
    startWorkspaceSocket(
      scope,
      {
        revalidate: () => new Promise((resolve) => waiting.push(resolve)),
        status: (value) => calls.push(["status", value]),
        refresh: async (topic) => calls.push(["tick", topic]),
        observe: (isCurrent) => ({
          files: async () => calls.push(["files", scope, isCurrent()]),
          domains: async () => calls.push(["domains", scope, isCurrent()]),
          channels: async () => calls.push(["channels", scope, isCurrent()]),
        }),
      },
      host,
      (url) => {
        const socket = {
          url,
          close() {
            this.closed = true;
            this.onclose?.();
          },
        };
        sockets.push(socket);
        return socket;
      },
    );
  return { sockets, calls, waiting, start };
}

test("parking detaches handlers, hides reconnect status, and urgent resume bypasses coalescing", async () => {
  const { host, show, timers } = page();
  const { sockets, calls, waiting, start } = transport(host);
  const stop = start("workspace-A");
  const first = sockets[0];
  first.onopen();
  await tick();
  waiting.shift()(true);
  await tick();
  const staleMessage = first.onmessage;
  const staleClose = first.onclose;
  host.dispatchEvent(new Event("offline"));
  assert.ok(first.closed);
  assert.equal(first.onclose, null);
  assert.equal(timers.size, 0);
  show(false);
  host.dispatchEvent(new Event("online"));
  assert.equal(sockets.length, 1);
  staleMessage({ data: '{"scope":"boards"}' });
  staleClose();
  show(true);
  host.dispatchEvent(new Event("pageshow"));
  assert.equal(sockets.length, 2);
  sockets[1].onopen();
  await tick();
  assert.equal(
    waiting.length,
    1,
    "urgent recovery runs inside the 750ms interval",
  );
  waiting.shift()(true);
  await tick();
  assert.equal(calls.filter(([call]) => call === "domains").length, 2);
  assert.equal(
    calls.some(([call, value]) => call === "status" && value),
    false,
  );
  assert.equal(
    calls.some(([call]) => call === "tick"),
    false,
  );
  stop();
});

test("a parked, replaced-scope or signed-out socket cannot apply pending authorized recovery", async () => {
  const { host, show } = page();
  const { sockets, calls, waiting, start } = transport(host);
  const stopA = start("workspace-A");
  sockets[0].onopen();
  await tick();
  host.dispatchEvent(new Event("pagehide"));
  host.dispatchEvent(new Event("pageshow"));
  sockets[1].onopen();
  waiting.shift()(true);
  await tick();
  assert.equal(
    calls.some(([call]) => call === "domains"),
    false,
  );
  stopA();
  const stopB = start("workspace-B");
  sockets[2].onopen();
  await tick();
  waiting.shift()(true);
  await tick();
  assert.equal(
    calls.some(([, scope]) => scope === "workspace-A"),
    false,
  );
  stopB();
  waiting.shift()(true);
  await tick();
  show(false);
  show(true);
  assert.equal(sockets.length, 3);
  assert.equal(
    calls.some(([, scope]) => scope === "workspace-B"),
    false,
  );
});

test("a socket that closes during tab grace triggers urgent recovery after reconnecting", async () => {
  const { host, show, advance } = page();
  const { sockets, calls, waiting, start } = transport(host);
  const stop = start("workspace-A");
  sockets[0].onopen();
  await tick();
  waiting.shift()(true);
  await tick();
  assert.equal(calls.filter(([call]) => call === "domains").length, 1);
  assert.equal(calls.filter(([call]) => call === "files").length, 1);

  show(false);
  sockets[0].onclose();
  advance(5_000);
  show(true);
  assert.equal(sockets.length, 2);
  assert.equal(
    waiting.length,
    0,
    "wait for the new socket handshake instead of running a pre-connect refresh",
  );
  sockets[1].onopen();
  await tick();
  assert.equal(
    waiting.length,
    1,
    "reconnecting after a grace disconnect bypasses the 750ms coalesce window",
  );
  waiting.shift()(true);
  await tick();
  assert.equal(calls.filter(([call]) => call === "domains").length, 2);
  assert.equal(calls.filter(([call]) => call === "files").length, 2);
  stop();
});
