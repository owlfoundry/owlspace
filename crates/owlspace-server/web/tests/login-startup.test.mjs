import { accountKey } from "../src/api/query-keys.ts";
import assert from "node:assert/strict";
import { test } from "node:test";
import { onlineManager, QueryClientProvider } from "@tanstack/react-query";
import { act, createElement as h } from "react";
import { MemoryRouter } from "react-router";
import { lifecycleHarness } from "./lifecycle-harness.mjs";
import { createTestDom } from "./test-dom.mjs";

for (const waitingOn of [
  "slow session",
  "paused session",
  "paused capabilities",
]) {
  test(`warm login shows startup feedback for ${waitingOn}`, async (t) => {
    const dom = createTestDom();
    dom.document.cookie = "";
    let entry;
    const read = Promise.withResolvers();
    const { vite, root } = await lifecycleHarness(
      t,
      {
        fetch: t.mock.fn(() => read.promise),
        sessionStorage: {
          getItem: () => entry ?? null,
          setItem: (_key, value) => {
            entry = value;
          },
        },
      },
      { dom },
    );
    const { App } = await vite.ssrLoadModule("/src/App.tsx");
    const { queryClient } = await vite.ssrLoadModule("/src/api/session.ts");
    const { cacheOwlAuthConfig } = await vite.ssrLoadModule(
      "/src/api/owlauth-config-cache.ts",
    );
    cacheOwlAuthConfig({ providers: [], email_proof_modes: ["otp"] });
    const initiallyOnline = onlineManager.isOnline();
    onlineManager.setOnline(waitingOn === "slow session");
    if (waitingOn === "paused capabilities") {
      queryClient.setQueryDefaults(accountKey("session", "current"), {
        refetchOnMount: false,
      });
      queryClient.setQueryData(
        accountKey("session", "current", { epoch: 0 }),
        null,
      );
    }
    const loading = () =>
      dom.findAll(
        dom.container,
        (n) => n.getAttribute?.("class") === "skeleton",
      ).length;
    const render = () =>
      root.render(
        h(
          QueryClientProvider,
          { client: queryClient },
          h(MemoryRouter, { initialEntries: ["/login"] }, h(App)),
        ),
      );
    t.mock.timers.enable({ apis: ["setTimeout"] });
    try {
      await act(render);
      if (waitingOn === "slow session") {
        assert.equal(loading(), 0);
        await act(() => t.mock.timers.tick(249));
        assert.equal(loading(), 0);
        await act(() => t.mock.timers.tick(1));
        assert.equal(loading(), 1);
      } else {
        const key =
          waitingOn === "paused session"
            ? accountKey("session", "current", { epoch: 0 })
            : accountKey("capabilities", "discovery", {
                epoch: 0,
                authenticated: false,
              });
        assert.equal(queryClient.getQueryState(key)?.fetchStatus, "paused");
        assert.equal(
          loading(),
          1,
          "feedback is visible without waiting for the grace timer",
        );
      }
      assert.match(dom.container.textContent, /Opening OwlSpace/);
    } finally {
      await act(() => root.unmount());
      queryClient.clear();
      read.resolve(new globalThis.Response(null, { status: 401 }));
      onlineManager.setOnline(initiallyOnline);
    }
  });
}
