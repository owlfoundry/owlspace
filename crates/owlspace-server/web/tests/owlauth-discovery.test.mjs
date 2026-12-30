import { accountKey } from "../src/api/query-keys.ts";
import assert from "node:assert/strict";
import { test } from "node:test";
import { URL } from "node:url";
import { QueryClientProvider } from "@tanstack/react-query";
import { act, createElement as h } from "react";
import { lifecycleHarness } from "./lifecycle-harness.mjs";

const configPath = "/api/browser/auth/owlauth/config";
const cached = {
  providers: [{ key: "gh", kind: "github", display_name: "GitHub" }],
  email_proof_modes: ["otp"],
};
const refreshed = { providers: [], email_proof_modes: ["magic_link"] };

for (const enabled of [false, true]) {
  test(`capabilities with OwlAuth ${enabled ? "enabled" : "disabled"} ${enabled ? "start discovery before the login view mounts" : "do not fetch discovery"}`, async (t) => {
    const stored = new Map();
    const configRequested = Promise.withResolvers();
    const configResult = Promise.withResolvers();
    let requests = 0;
    const { vite, root } = await lifecycleHarness(t, {
      sessionStorage: {
        getItem: (key) => stored.get(key) ?? null,
        setItem: (key, value) => stored.set(key, value),
      },
      fetch: async (request) => {
        const { pathname } = new URL(request.url);
        if (pathname === configPath) {
          requests++;
          configRequested.resolve();
          return configResult.promise;
        }
        assert.equal(pathname, "/api/browser/capabilities");
        return globalThis.Response.json({ auth_owlauth: enabled });
      },
    });
    const { queryClient, useCapabilities, useOwlAuthConfig } =
      await vite.ssrLoadModule("/src/api/session.ts");
    const { cacheOwlAuthConfig, readOwlAuthConfig } = await vite.ssrLoadModule(
      "/src/api/owlauth-config-cache.ts",
    );
    cacheOwlAuthConfig(cached);
    let snapshot;
    function Consumer() {
      const query = useOwlAuthConfig(enabled);
      snapshot = {
        data: query.data,
        isPending: query.isPending,
        isFetching: query.isFetching,
      };
      return null;
    }
    function Entry({ showLogin }) {
      const capabilities = useCapabilities(false);
      return showLogin && capabilities.data ? h(Consumer) : null;
    }
    const render = (showLogin) =>
      root.render(
        h(
          QueryClientProvider,
          { client: queryClient },
          h(Entry, { showLogin }),
        ),
      );
    try {
      await act(() => render(false));
      if (!enabled) {
        await act(() => render(true));
        assert.equal(requests, 0);
        return;
      }
      await configRequested.promise;
      await act(() => render(true));
      assert.deepEqual(snapshot, {
        data: cached,
        isPending: false,
        isFetching: true,
      });
      assert.equal(requests, 1);
      await act(async () => {
        configResult.resolve(globalThis.Response.json(refreshed));
        await queryClient
          .getQueryCache()
          .find({ queryKey: accountKey("owlauth-config", "config") }).promise;
      });
      assert.deepEqual(readOwlAuthConfig(), refreshed);
    } finally {
      await act(() => root.unmount());
      queryClient.clear();
    }
  });
}

test("public config storage expires and purges entries that cannot seed discovery", async (t) => {
  const start = 1_800_000_000_000;
  let now = start;
  t.mock.method(Date, "now", () => now);
  let entry;
  const { vite } = await lifecycleHarness(t, {
    sessionStorage: {
      getItem: () => entry ?? null,
      setItem: (_key, value) => {
        entry = value;
      },
      removeItem: () => {
        entry = undefined;
      },
    },
  });
  const { cacheOwlAuthConfig, readOwlAuthConfig } = await vite.ssrLoadModule(
    "/src/api/owlauth-config-cache.ts",
  );
  const envelope = (config, cachedAt = start) =>
    JSON.stringify({ cachedAt, config });
  const withKey = (key) => ({
    ...cached,
    providers: [{ ...cached.providers[0], key }],
  });
  for (const [reason, value] of [
    ["invalid JSON", "{"],
    ["empty envelope", "null"],
    ["legacy format without timestamp", JSON.stringify(cached)],
    ["malformed config", envelope({ providers: [{}], email_proof_modes: [] })],
    [
      "nonfinite timestamp",
      `{"cachedAt":1e999,"config":${JSON.stringify(cached)}}`,
    ],
    ["future timestamp", envelope(cached, start + 1)],
    ["unknown timestamp type", envelope(cached, String(start))],
    ...["", "g h", "gh\n", "猫", "a".repeat(65)].map((key) => [
      `invalid provider key ${JSON.stringify(key)}`,
      envelope(withKey(key)),
    ]),
  ]) {
    entry = value;
    assert.equal(readOwlAuthConfig(), undefined, reason);
    assert.equal(entry, undefined, `${reason}: purge the entry`);
  }

  const config = withKey(`A0._-${"a".repeat(59)}`);
  cacheOwlAuthConfig({
    ...config,
    providers: [{ ...config.providers[0], extra: "ignored" }],
    extra: "ignored",
  });
  assert.deepEqual(JSON.parse(entry), { cachedAt: start, config });
  now += 10 * 60_000 - 1;
  assert.deepEqual(readOwlAuthConfig(), config);
  now++;
  assert.equal(readOwlAuthConfig(), undefined);
  assert.equal(entry, undefined);

  cacheOwlAuthConfig(config);
  cacheOwlAuthConfig(withKey("g h"));
  assert.equal(entry, undefined, "an invalid refresh clears the seed");
});
