import assert from "node:assert/strict";
import { test } from "node:test";
import { setImmediate } from "node:timers";
import { fileURLToPath, URL } from "node:url";
import { createServer } from "vite";

const { Event, EventTarget } = globalThis;
const pending = { provider: "codex", status: "pending", challenge: null };
const challenge = {
  provider: "codex",
  status: "running",
  challenge: { page: "codex", user_code: "FKE1-ME43" },
};
const flush = () => new Promise((resolve) => setImmediate(resolve));

async function harness(t) {
  const vite = await createServer({
    root: fileURLToPath(new URL("../", import.meta.url)),
    configFile: false,
    server: { middlewareMode: true, ws: false },
  });
  t.after(() => vite.close());
  const { DeviceLoginSession, loginActive } = await vite.ssrLoadModule(
    "/src/pages/fleet/device-login.ts",
  );
  const page = new EventTarget();
  const host = new EventTarget();
  const calls = [];
  const updates = [];
  const publication = t.mock.fn();
  const rejected = new Error("Core rejected creation");
  const create = () => {
    const session = new DeviceLoginSession(
      (action, operation, signal, provider) =>
        new Promise((resolve, reject) => {
          calls.push({ action, operation, signal, provider, resolve, reject });
        }),
      (error) => error === rejected,
      (state) => updates.push(state),
      publication,
      page,
      host,
    );
    t.after(() => session.dispose());
    return session;
  };
  const visibility = (hidden) => {
    page.hidden = hidden;
    page.dispatchEvent(new Event("visibilitychange"));
  };
  const current = () => updates.at(-1);
  return {
    calls,
    current,
    create,
    visibility,
    host,
    publication,
    loginActive,
    rejected,
  };
}

test("official device page can hide the PWA; return rechecks the same operation without a hidden timer", async (t) => {
  const h = await harness(t);
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const session = h.create();
  const started = session.start("current", "codex");
  assert.equal(h.calls[0].provider, "codex");
  h.calls[0].resolve(challenge);
  await started;
  assert.deepEqual(h.current().record, challenge);
  // A foreground renewal was already in flight when the official page opened.
  t.mock.timers.tick(4_000);
  assert.equal(h.calls[1].action, "check");
  h.visibility(true);
  assert.equal(h.calls[1].signal.aborted, true);
  assert.equal(h.current().record.challenge, null);
  h.calls[1].resolve(challenge);
  h.host.dispatchEvent(new Event("online"));
  t.mock.timers.tick(50_000);
  await flush();
  assert.equal(h.calls.length, 2);
  assert.equal(h.current().record.challenge, null);
  h.visibility(false);
  assert.equal(h.calls[2].action, "check");
  assert.equal(h.calls[2].operation, "current");
  h.calls[2].resolve({
    provider: "codex",
    status: "succeeded",
    challenge: null,
  });
  await flush();
  assert.equal(h.current().record.status, "succeeded");
  assert.equal(h.publication.mock.callCount(), 1);
  t.mock.timers.tick(8_000);
  assert.equal(h.calls.length, 3);
});

test("switching Browser identity or Machine aborts the former scope and drops its late challenge", async (t) => {
  const h = await harness(t);
  const former = h.create();
  const starting = former.start("former", "codex");
  former.dispose();
  assert.equal(h.calls[0].signal.aborted, true);
  const current = h.create();
  const started = current.start("new", "codex");
  h.calls[1].resolve(pending);
  await started;
  h.calls[0].resolve(challenge);
  await starting;
  assert.equal(h.current().operation, "new");
  assert.deepEqual(h.current().record, pending);
  assert.equal(h.publication.mock.callCount(), 0);
});

test("definite create rejection stays visible; ambiguous create is reconciled without another POST", async (t) => {
  const h = await harness(t);
  const session = h.create();
  const first = session.start("rejected", "codex");
  h.calls[0].reject(h.rejected);
  await first;
  h.host.dispatchEvent(new Event("online"));
  assert.equal(h.calls.length, 1);
  assert.equal(h.current().error, h.rejected);
  const second = session.start("unknown", "codex");
  h.calls[1].reject(new TypeError("disconnected"));
  await second;
  assert.equal(h.current().verifying, true);
  h.host.dispatchEvent(new Event("online"));
  assert.equal(h.calls[2].operation, "unknown");
  assert.equal(h.calls[2].action, "check");
  h.calls[2].resolve(challenge);
  await flush();
  assert.deepEqual(h.current().record, challenge);
});

test("cancel and renew transport loss hide the code and wait for Core's terminal status", async (t) => {
  const h = await harness(t);
  const session = h.create();
  const started = session.start("same", "codex");
  h.calls[0].resolve(challenge);
  await started;
  h.host.dispatchEvent(new Event("online"));
  h.calls[1].reject(new TypeError("lost renew"));
  await flush();
  assert.equal(h.current().record.challenge, null);
  assert.equal(h.current().verifying, true);
  assert.equal(h.loginActive(h.current()), true);
  const cancelled = session.cancel();
  assert.equal(h.calls[2].action, "cancel");
  assert.equal(h.calls[2].operation, "same");
  h.calls[2].reject(new TypeError("lost cancel"));
  await cancelled;
  assert.equal(h.loginActive(h.current()), true);
  h.host.dispatchEvent(new Event("online"));
  assert.equal(h.calls[3].action, "check");
  assert.equal(h.calls[3].operation, "same");
  h.calls[3].resolve({ status: "cancelled", challenge: null });
  await flush();
  assert.equal(h.current().record.status, "cancelled");
  const next = session.start("next", "codex");
  h.calls[4].resolve(pending);
  await next;
  h.host.dispatchEvent(new Event("online"));
  h.calls[5].resolve({ status: "expired", challenge: null });
  await flush();
  assert.equal(h.current().record.status, "expired");
  assert.equal(h.loginActive(h.current()), false);
  assert.equal(h.publication.mock.callCount(), 0);
});
