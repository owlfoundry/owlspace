/* global Request, Response, structuredClone */
import assert from "node:assert/strict";
import { registerHooks } from "node:module";
import { setImmediate } from "node:timers/promises";
import { test } from "node:test";

// Use actual Worker code with an in-memory platform boundary. The local Gateway
// suite separately exercises Wrangler; it has no Cloudflare Container backend.
const shim = `data:text/javascript,${encodeURIComponent(`
  export class DurableObject { constructor(ctx, env) { Object.assign(this, {ctx, env}); } }
  export class WorkerEntrypoint extends DurableObject {}
`)}`;
const hooks = registerHooks({
  resolve(specifier, context, nextResolve) {
    if (specifier === "cloudflare:workers") {
      return { url: shim, shortCircuit: true };
    }
    if (specifier === "./transport")
      return nextResolve("./transport.ts", context);
    return nextResolve(specifier, context);
  },
});
const { CoreWake, CoreAppContainerDO } = await import("../src/container.ts");
const { CoreSchedulerDO, armFrom, coreFetch } =
  await import("../src/transport.ts");
hooks.deregister();

const url = "http://core-wake.internal/wake";
const id = "originating-replica";
const request = (deadline) =>
  new Request(url, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ deadline }),
  });

function app(running, probeReady = () => new Response(null, { status: 200 })) {
  const calls = [];
  const container = {
    running,
    images: { base: "test-image" },
    async interceptOutboundHttp(host, fetcher) {
      calls.push(["intercept", host, fetcher]);
    },
    async setInactivityTimeout(ms) {
      calls.push(["idle", ms]);
    },
    start() {
      calls.push(["start"]);
      this.running = true;
    },
    getTcpPort(port) {
      assert.equal(port, 8080);
      return {
        fetch: async (input) => {
          const url = typeof input === "string" ? input : input.url;
          calls.push(["request", url]);
          if (url === "http://container/readyz") return probeReady();
          return new Response(null, { status: 200 });
        },
      };
    },
  };
  let restoring;
  const ctx = {
    id,
    container,
    exports: { CoreWake: ({ props }) => props },
    blockConcurrencyWhile(callback) {
      calls.push(["block"]);
      restoring = callback();
      return restoring;
    },
  };
  return { object: new CoreAppContainerDO(ctx, {}), calls, restoring };
}

test("a running container restores its original interceptor and idle timeout in the constructor", async () => {
  const { object, calls, restoring } = app(true);
  await restoring;
  assert.equal(object.keepAlive(), true);
  assert.deepEqual(calls, [
    ["block"],
    ["intercept", "core-wake.internal", { id }],
    ["idle", 120_000],
  ]);
});

test("a stopped container installs its interceptor before starting and waits for Core readiness", async () => {
  const ready = Promise.withResolvers();
  const { object, calls } = app(false, () => ready.promise);
  assert.equal(object.keepAlive(), false);
  assert.deepEqual(calls, []);
  const request = object.fetch(new Request("https://gateway.test/api/file"));
  const beforeReady = [
    ["intercept", "core-wake.internal", { id }],
    ["start"],
    ["idle", 120_000],
    ["request", "http://container/readyz"],
  ];
  try {
    await setImmediate();
    assert.deepEqual(calls, beforeReady);
  } finally {
    ready.resolve(new Response(null, { status: 200 }));
  }
  assert.equal((await request).status, 200);
  assert.deepEqual(calls, [
    ...beforeReady,
    ["request", "http://container/api/file"],
  ]);
});

function schedulerStorage(calls) {
  let alarm = null;
  const values = new Map();
  let serialized = Promise.resolve();
  let failNext = false;
  const storage = {
    get: (key) => structuredClone(values.get(key)),
    put: (key, value) => values.set(key, structuredClone(value)),
    getAlarm: () => alarm,
    deleteAlarm: () => {
      alarm = null;
    },
    setAlarm(at) {
      calls.push(["alarm", at]);
      alarm = at;
    },
  };
  return {
    ...storage,
    transaction(fn) {
      const result = serialized.then(async () => {
        if (failNext) {
          failNext = false;
          throw new Error("interrupted settlement");
        }
        return fn(storage);
      });
      serialized = result.catch(() => {});
      return result;
    },
    failNextTransaction() {
      failNext = true;
    },
    async fire(scheduler, wait = true) {
      assert.notEqual(alarm, null);
      assert.ok(alarm <= Date.now());
      alarm = null;
      await scheduler.alarm();
      if (wait) await Promise.all(scheduler.ctx.background);
    },
  };
}

function wake() {
  const calls = [];
  const scheduler = new CoreSchedulerDO(
    { storage: schedulerStorage(calls) },
    {},
  );
  const entrypoint = new CoreWake(
    { props: { id } },
    {
      CORE_REPLICA_PREFIX: "another-pool",
      CORE_LOCATION_HINT: "enam",
      CORE_APP: {
        idFromString(value) {
          assert.equal(value, id);
          return id;
        },
        get(value, options) {
          assert.equal(value, id);
          assert.equal(options, undefined);
          return {
            keepAlive() {
              calls.push(["keepalive", value]);
            },
          };
        },
      },
      CORE_SCHEDULER: {
        idFromName(name) {
          assert.equal(name, "core-jobs");
          return name;
        },
        get(name) {
          assert.equal(name, "core-jobs");
          return scheduler;
        },
      },
    },
  );
  return { entrypoint, calls };
}

test("CoreWake uses the originating replica ID and only advances the alarm", async () => {
  const { entrypoint, calls } = wake();
  for (const at of [1000, 2000, 900]) {
    assert.equal((await entrypoint.fetch(request(at))).status, 204);
  }
  assert.deepEqual(
    calls.filter(([kind]) => kind === "keepalive"),
    [
      ["keepalive", id],
      ["keepalive", id],
      ["keepalive", id],
    ],
  );
  assert.deepEqual(
    calls.filter(([kind]) => kind === "alarm"),
    [
      ["alarm", 1000],
      ["alarm", 900],
    ],
  );
});

test("CoreWake rejects wrong paths, methods, deadline values, and oversized bodies without effects", async () => {
  const { entrypoint, calls } = wake();
  assert.equal(
    (await entrypoint.fetch(new Request(`${url}/extra`))).status,
    404,
  );
  assert.equal((await entrypoint.fetch(new Request(url))).status, 405);
  for (const at of [-1, 0, 0.25, "1000", null]) {
    assert.equal((await entrypoint.fetch(request(at))).status, 400);
  }
  assert.equal((await entrypoint.fetch(request("a".repeat(256)))).status, 413);
  assert.deepEqual(calls, []);
});

function fixtureScheduler(fetch) {
  const calls = [];
  const storage = schedulerStorage(calls);
  const env = {
    INTERNAL_SHARED_SECRET: "fixture-secret",
    CORE_APP: {
      idFromName: (name) => name,
      get: () => ({ fetch }),
    },
  };
  const replacement = () =>
    new CoreSchedulerDO(
      {
        storage,
        background: [],
        waitUntil(work) {
          this.background.push(work);
        },
      },
      env,
    );
  return { storage, replacement };
}

const clean = () => Response.json({ processed: 0, next_wake_at: null });

test("an unknown mutation commit schedules a due tick without incrementing sweep failures", async (t) => {
  t.mock.timers.enable({ apis: ["Date"], now: 1_000_000 });
  t.mock.method(Math, "random", () => 0);
  const { storage, replacement } = fixtureScheduler(
    () => new Response(null, { status: 503 }),
  );
  const env = {
    CORE_SCHEDULER: { idFromName: (name) => name, get: replacement },
  };
  await armFrom(env, new Response(null, { status: 503 }), true);
  assert.equal(storage.getAlarm(), Date.now() + 30_000);
  t.mock.timers.setTime(storage.getAlarm());
  await storage.fire(replacement());
  assert.equal(
    storage.getAlarm(),
    Date.now() + 30_000,
    "first failed sweep starts its own ramp",
  );
});

test("failed tick retries from completion with a persisted ramp and resets on success", async (t) => {
  t.mock.timers.enable({ apis: ["Date"], now: 1_000_000 });
  t.mock.method(Math, "random", () => 0.25);
  let failed = true;
  const { storage, replacement } = fixtureScheduler(() => {
    const now = Date.now();
    t.mock.timers.setTime(now + 2_000);
    return failed ? new Response(null, { status: 503 }) : clean();
  });
  await replacement().armEarlier(Date.now());
  for (const delay of [30_250, 60_250, 180_250, 300_250, 900_000, 900_000]) {
    await storage.fire(replacement());
    assert.equal(storage.getAlarm(), Date.now() + delay);
    t.mock.timers.setTime(storage.getAlarm());
  }
  failed = false;
  await storage.fire(replacement());
  assert.equal(storage.getAlarm(), null);
  failed = true;
  await replacement().armEarlier(Date.now());
  await storage.fire(replacement());
  assert.equal(storage.getAlarm(), Date.now() + 30_250);
});

const wakeHeader = (at) => ({
  "x-owlspace-next-wake-at": new Date(at).toISOString(),
});

test("failed ticks ignore their own overdue wake, keep a future wake and allow healthy backlog", async (t) => {
  t.mock.timers.enable({ apis: ["Date"], now: 1_000_000 });
  t.mock.method(Math, "random", () => 0);
  const results = [
    () =>
      new Response(null, { status: 503, headers: wakeHeader(Date.now() - 1) }),
    () => new Response(null, { status: 503, headers: wakeHeader(Date.now()) }),
    () => new Response(null, { status: 503 }),
    () =>
      new Response(null, {
        status: 503,
        headers: wakeHeader(Date.now() + 5_000),
      }),
    () =>
      Response.json({
        processed: 20,
        next_wake_at: new Date(Date.now()).toISOString(),
      }),
    clean,
  ];
  const { storage, replacement } = fixtureScheduler(() => results.shift()());
  await replacement().armEarlier(Date.now());
  for (const delay of [30_000, 60_000, 180_000, 5_000, 0]) {
    await storage.fire(replacement());
    assert.equal(storage.getAlarm(), Date.now() + delay);
    t.mock.timers.setTime(storage.getAlarm());
  }
  await storage.fire(replacement());
  assert.equal(storage.getAlarm(), null);
});

test("unknown mutation traffic cannot advance a failed tick but a concurrent commit can", async (t) => {
  t.mock.timers.enable({ apis: ["Date"], now: 1_000_000 });
  t.mock.method(Math, "random", () => 0);
  const pending = Promise.withResolvers();
  let attempts = 0;
  const { storage, replacement } = fixtureScheduler(() => {
    attempts += 1;
    return attempts === 2
      ? pending.promise
      : new Response(null, { status: 503 });
  });
  const env = {
    CORE_SCHEDULER: { idFromName: (name) => name, get: replacement },
  };
  const unknown = () => armFrom(env, new Response(null, { status: 503 }), true);
  await replacement().armEarlier(Date.now());
  await storage.fire(replacement());
  t.mock.timers.setTime(storage.getAlarm());
  const running = replacement();
  await storage.fire(running, false);
  await unknown();
  pending.resolve(
    new Response(null, { status: 503, headers: wakeHeader(Date.now()) }),
  );
  await Promise.all(running.ctx.background);
  const retry = Date.now() + 60_000;
  assert.equal(storage.getAlarm(), retry);
  await unknown();
  assert.equal(storage.getAlarm(), retry);
  const committed = Date.now() + 1_000;
  await armFrom(
    env,
    new Response(null, { headers: wakeHeader(committed) }),
    true,
  );
  assert.equal(storage.getAlarm(), committed);
});

test("an unknown mutation during a retry survives a successful empty result", async (t) => {
  t.mock.timers.enable({ apis: ["Date"], now: 1_000_000 });
  t.mock.method(Math, "random", () => 0);
  const pending = Promise.withResolvers();
  const results = [
    new Response(null, { status: 503 }),
    pending.promise,
    clean(),
  ];
  const { storage, replacement } = fixtureScheduler(() => results.shift());
  const env = {
    CORE_SCHEDULER: { idFromName: (name) => name, get: replacement },
  };
  await replacement().armEarlier(Date.now());
  await storage.fire(replacement());
  t.mock.timers.setTime(storage.getAlarm());
  const running = replacement();
  await storage.fire(running, false);
  await armFrom(env, new Response(null, { status: 503 }), true);
  assert.ok(storage.getAlarm() > Date.now());
  pending.resolve(clean());
  await Promise.all(running.ctx.background);
  assert.equal(storage.getAlarm(), Date.now() + 30_000);
  t.mock.timers.setTime(storage.getAlarm());
  await storage.fire(replacement());
  assert.equal(storage.getAlarm(), null);
  assert.deepEqual(results, []);
});

test("maintenance can supply its own due hint while its retry is independent of the failed tick", async (t) => {
  t.mock.timers.enable({ apis: ["Date"], now: 1_000_000 });
  t.mock.method(Math, "random", () => 0);
  const operations = [];
  const { storage, replacement } = fixtureScheduler((request) => {
    const operation = new URL(request.url).pathname.split("/").at(-1);
    operations.push(operation);
    if (operations.length <= 2) {
      return new Response(null, {
        status: 503,
        headers: wakeHeader(Date.now()),
      });
    }
    return clean();
  });
  await replacement().scheduleMaintenance();
  await storage.fire(replacement());
  assert.equal(storage.getAlarm(), Date.now());
  await storage.fire(replacement());
  assert.equal(storage.getAlarm(), Date.now() + 30_000);
  t.mock.timers.setTime(storage.getAlarm());
  await storage.fire(replacement());
  assert.deepEqual(operations, ["tick", "maintenance", "tick", "maintenance"]);
  assert.equal(storage.getAlarm(), null);
});

test("cron persists due and maintenance separately, preserving a concurrent real wake and retrying maintenance", async (t) => {
  t.mock.timers.enable({ apis: ["Date"], now: 1_000_000 });
  t.mock.method(Math, "random", () => 0);
  const pending = Promise.withResolvers();
  const entered = Promise.withResolvers();
  const operations = [];
  const { storage, replacement } = fixtureScheduler((request) => {
    const path = new URL(request.url).pathname;
    const tick = path === "/internal/jobs/tick";
    operations.push(tick ? "tick" : "maintenance");
    if (tick) return clean();
    if (operations.length === 2) {
      entered.resolve();
      return pending.promise;
    }
    return clean();
  });
  await replacement().scheduleMaintenance();
  assert.equal(storage.getAlarm(), Date.now());
  const running = replacement();
  await storage.fire(running, false);
  await entered.promise;
  await running.ctx.background[0]; // cron's tick has settled; maintenance is still in flight
  await replacement().armEarlier(Date.now() + 10_000);
  assert.deepEqual(operations.sort(), ["maintenance", "tick"]);
  assert.equal(storage.getAlarm(), Date.now() + 10_000);
  t.mock.timers.setTime(storage.getAlarm());
  await replacement().scheduleMaintenance();
  await storage.fire(replacement());
  assert.equal(operations.at(-1), "tick");
  pending.resolve(new Response(null, { status: 503 }));
  await Promise.all(running.ctx.background);
  assert.equal(storage.getAlarm(), Date.now() + 30_000);
  t.mock.timers.setTime(storage.getAlarm());
  await storage.fire(replacement());
  assert.equal(operations.at(-1), "maintenance");
  assert.equal(storage.getAlarm(), null);
});

test("a clean maintenance result cannot consume a later cron request", async (t) => {
  t.mock.timers.enable({ apis: ["Date"], now: 1_000_000 });
  const pending = Promise.withResolvers();
  const operations = [];
  const { storage, replacement } = fixtureScheduler((request) => {
    const operation = new URL(request.url).pathname.split("/").at(-1);
    operations.push(operation);
    if (operation === "maintenance" && operations.length === 2)
      return pending.promise;
    return clean();
  });
  await replacement().scheduleMaintenance();
  const running = replacement();
  await storage.fire(running, false);
  await running.ctx.background[0];
  assert.deepEqual(operations, ["tick", "maintenance"]);

  t.mock.timers.setTime(Date.now() + 10_000);
  await replacement().scheduleMaintenance();
  await storage.fire(replacement());
  assert.deepEqual(operations, ["tick", "maintenance", "tick"]);
  pending.resolve(clean());
  await Promise.all(running.ctx.background);

  assert.equal(storage.getAlarm(), Date.now());
  await storage.fire(replacement());
  assert.deepEqual(operations, ["tick", "maintenance", "tick", "maintenance"]);
  assert.equal(storage.getAlarm(), null);
});

test("a queued hint cannot strand an interrupted maintenance settlement", async (t) => {
  t.mock.timers.enable({ apis: ["Date"], now: 1_000_000 });
  const pending = Promise.withResolvers();
  let attempts = 0;
  const { storage, replacement } = fixtureScheduler((request) => {
    if (
      new URL(request.url).pathname.endsWith("maintenance") &&
      ++attempts === 1
    )
      return pending.promise;
    return clean();
  });
  await replacement().scheduleMaintenance();
  const running = replacement();
  await storage.fire(running, false);
  await running.ctx.background[0];
  const distant = Date.now() + 300_000;
  await replacement().armEarlier(distant);
  storage.failNextTransaction();
  pending.resolve(clean());
  await Promise.all(running.ctx.background);
  assert.equal(storage.getAlarm(), Date.now() + 65_000);
  t.mock.timers.setTime(storage.getAlarm());
  await storage.fire(replacement());
  assert.equal(attempts, 2);
  assert.equal(storage.getAlarm(), distant);
});

test("replica naming and placement apply only to requests through the container binding", async (t) => {
  t.mock.method(Math, "random", () => 0.7);
  const calls = [];
  const env = {
    CORE_REPLICA_COUNT: 3,
    CORE_APP: {
      idFromName: (name) => name,
      get(...args) {
        calls.push(args);
        return { fetch: () => new Response(null) };
      },
    },
  };
  const request = new Request("https://gateway.test/api/file?a=1");
  await coreFetch(env, request, false);
  await coreFetch(
    {
      ...env,
      CORE_REPLICA_PREFIX: " replacement_2 ",
      CORE_LOCATION_HINT: "enam",
    },
    request,
    false,
  );
  await coreFetch({ ...env, CORE_LOCATION_HINT: "invalid" }, request, false);
  for (const CORE_REPLICA_PREFIX of ["", "   ", "has space", "a/b"]) {
    await coreFetch({ ...env, CORE_REPLICA_PREFIX }, request, false);
  }
  t.mock.method(globalThis, "fetch", (request) => {
    assert.equal(request.url, "https://core.test/api/file?a=1");
    return new Response(null);
  });
  await coreFetch(
    { ...env, CORE_ORIGIN: "https://core.test", CORE_LOCATION_HINT: "enam" },
    request,
    false,
  );
  assert.deepEqual(calls, [
    ["core-2"],
    ["replacement_2-2", { locationHint: "enam" }],
    ["core-2"],
    ...Array.from({ length: 4 }, () => ["core-2"]),
  ]);
});
