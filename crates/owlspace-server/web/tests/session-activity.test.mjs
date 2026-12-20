import assert from "node:assert/strict";
import { test } from "node:test";
import { setImmediate } from "node:timers/promises";
import {
  renewalDelay,
  watchSessionActivity,
} from "../src/api/session-activity.ts";

const { Event, EventTarget, Response } = globalThis;
const minute = 60_000;
const day = 24 * 60 * minute;

function page({ visible = true, focused = true } = {}) {
  let time = 0;
  const document = Object.assign(new EventTarget(), {
    hasFocus: () => focused,
    visibilityState: visible ? "visible" : "hidden",
  });
  const media = Object.assign(new EventTarget(), { matches: true });
  const host = Object.assign(new EventTarget(), {
    document,
    clearTimeout() {},
    matchMedia: () => media,
    navigator: { onLine: true },
    performance: { now: () => 0 },
    setTimeout: () => assert.fail("standalone activity does not need a timer"),
  });
  function emit(target, name, trusted = true) {
    const event = new Event(name);
    Object.defineProperty(event, "isTrusted", { value: trusted });
    target.dispatchEvent(event);
  }
  return {
    watch: (run) => watchSessionActivity(run, host, () => time),
    watchDefault: (run) => watchSessionActivity(run, host),
    advance: (duration) => (time += duration),
    action: (name, trusted) => emit(document, name, trusted),
    signal: (name) => emit(host, name),
    show(value) {
      document.visibilityState = value ? "visible" : "hidden";
      emit(document, "visibilitychange");
    },
    focus(value) {
      focused = value;
      emit(host, value ? "focus" : "blur");
    },
  };
}

const settle = () => setImmediate();

test("foreground entry, return and ongoing real actions renew without a trailing timer", async () => {
  const app = page();
  let renewals = 0;
  const watcher = app.watch(async () => {
    renewals++;
  });
  assert.equal(renewals, 1, "first visible entry");
  await settle();
  app.advance(4 * minute);
  app.action("keydown");
  assert.equal(renewals, 1, "input burst stays coalesced");
  app.advance(2 * minute);
  app.action("wheel", false);
  assert.equal(renewals, 1, "a synthetic event is not activity");
  app.action("wheel");
  app.action("pointerdown");
  assert.equal(renewals, 2, "ongoing use renews without a navigation");
  await settle();
  app.advance(3 * day);
  assert.equal(renewals, 2, "a foreground window left alone does not renew");
  app.signal("offline");
  app.signal("online");
  assert.equal(renewals, 2, "network recovery does not count");
  app.show(false);
  app.action("keydown");
  assert.equal(renewals, 2, "hidden input does not count");
  app.focus(false);
  app.show(true);
  assert.equal(renewals, 2, "visible without focus does not count");
  app.focus(true);
  assert.equal(renewals, 3, "return on Day 3 is eligible");
  await settle();
  app.signal("pagehide");
  app.advance(5 * day);
  app.signal("pageshow");
  assert.equal(renewals, 4, "restored foreground entry counts");
  watcher.dispose();
});

test("the default clock counts sleep even when the performance clock stalls", async (t) => {
  let wallTime = day;
  t.mock.method(Date, "now", () => wallTime);
  const app = page();
  let renewals = 0;
  const watcher = app.watchDefault(async () => {
    renewals++;
  });
  try {
    assert.equal(renewals, 1);
    await settle();
    app.signal("pagehide");
    wallTime += 3 * day;
    assert.equal(renewals, 1, "sleep does not trigger renewal");
    app.signal("pageshow");
    assert.equal(renewals, 2, "wake on Day 3 is eligible");
  } finally {
    watcher.dispose();
  }
});

test("the default clock permits one new request after a clock rollback", async (t) => {
  let wallTime = day;
  t.mock.method(Date, "now", () => wallTime);
  const app = page();
  let renewals = 0;
  const watcher = app.watchDefault(async () => {
    renewals++;
  });
  try {
    await settle();
    wallTime -= 2 * minute;
    app.action("keydown");
    assert.equal(renewals, 2);
    await settle();
    wallTime += minute;
    app.action("pointerdown");
    assert.equal(renewals, 2, "coalescing restarts at the corrected time");
  } finally {
    watcher.dispose();
  }
});

test("a short provider window advances the next eligible user action without a timer", async () => {
  const app = page();
  let renewals = 0;
  const watcher = app.watch(async () => {
    renewals++;
    return 3000;
  });
  try {
    await settle();
    app.advance(2000);
    app.action("wheel");
    assert.equal(renewals, 1);
    app.advance(2000);
    assert.equal(renewals, 1, "elapsed time alone never renews");
    app.action("keydown");
    assert.equal(renewals, 2, "real activity renews inside a short TTL");
  } finally {
    watcher.dispose();
  }
});

test("an HTTP 502 leaves the next real action eligible within a short provider window", async () => {
  const app = page();
  const responses = [
    new Response(null, {
      status: 204,
      headers: { "x-owlspace-renew-after-ms": "15000" },
    }),
    new Response("bad gateway", { status: 502 }),
    new Response(null, { status: 204 }),
  ];
  let renewals = 0;
  const watcher = app.watch(async () => renewalDelay(responses[renewals++]));
  try {
    await settle();
    app.advance(15_000);
    app.action("pointerdown");
    await settle();
    assert.equal(renewals, 2);
    app.advance(500);
    app.action("wheel");
    assert.equal(renewals, 2, "failures still coalesce fast repeated inputs");
    app.advance(1000);
    assert.equal(renewals, 2, "no automatic retry");
    app.action("keydown");
    assert.equal(renewals, 3, "the 502 does not fall back to five minutes");
    await settle();
    app.advance(15_000);
    app.action("keydown");
    assert.equal(renewals, 3, "a 204 without a hint restores default pacing");
  } finally {
    watcher.dispose();
  }
});

test("hidden initial load makes no write; replacing identity disposes an in-flight request", async () => {
  const app = page({ visible: false, focused: false });
  const started = [];
  let complete;
  const watcher = app.watch((signal) => {
    started.push(signal);
    return new Promise((resolve) => {
      complete = resolve;
    });
  });
  assert.equal(started.length, 0);
  app.show(true);
  app.focus(true);
  assert.equal(started.length, 1);
  app.advance(20 * minute);
  app.action("keydown");
  assert.equal(started.length, 1, "only one renewal may be in flight");
  watcher.dispose();
  assert.equal(started[0].aborted, true);
  complete();
  await settle();
  app.signal("pageshow");
  app.action("pointerdown");
  assert.equal(
    started.length,
    1,
    "disposed listeners cannot renew the prior identity",
  );
});
