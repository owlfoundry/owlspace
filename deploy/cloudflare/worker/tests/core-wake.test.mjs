/* global Request, Response */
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
const { CoreSchedulerDO } = await import("../src/transport.ts");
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

function wake() {
  let alarm = null;
  const calls = [];
  const scheduler = new CoreSchedulerDO(
    {
      storage: {
        transaction: (fn) =>
          fn({
            getAlarm: () => alarm,
            setAlarm(at) {
              calls.push(["alarm", at]);
              alarm = at;
            },
          }),
      },
    },
    {},
  );
  const entrypoint = new CoreWake(
    { props: { id } },
    {
      CORE_APP: {
        idFromString(value) {
          assert.equal(value, id);
          return id;
        },
        get(value) {
          assert.equal(value, id);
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
