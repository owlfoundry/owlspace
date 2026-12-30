import { accountKey } from "../src/api/query-keys.ts";
import assert from "node:assert/strict";
import { test } from "node:test";
import { URL } from "node:url";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, createElement as h } from "react";
import { MemoryRouter } from "react-router";
import { lifecycleHarness } from "./lifecycle-harness.mjs";
import { createTestDom } from "./test-dom.mjs";

const capabilities = { auth_owlauth: true, auth_local_password: false };
const providers = [
  { key: "google", display_name: "Google", kind: "oidc", brand: "google" },
  { key: "github", display_name: "GitHub", kind: "github" },
];

async function mountLogin(t, entry, { locale = "en", start, assign } = {}) {
  const dom = createTestDom();
  const url = new URL(entry, dom.document.baseURI);
  const historyState = { idx: 2, key: "fixture", usr: { marker: true } };
  const replaceState = t.mock.fn((_state, _title, newUrl) => {
    url.href = newUrl.href;
  });
  const events = new globalThis.EventTarget();
  Object.assign(dom.window, {
    location: url,
    history: { state: historyState, replaceState },
    addEventListener: events.addEventListener.bind(events),
    removeEventListener: events.removeEventListener.bind(events),
  });
  dom.document.cookie = "";
  const { vite, root } = await lifecycleHarness(
    t,
    {
      location: { origin: url.origin, assign },
      localStorage: {
        getItem: (key) => (key === "owlspace.locale" ? locale : null),
        setItem() {},
      },
      fetch: async (request) => {
        switch (new URL(request.url).pathname) {
          case "/api/browser/auth/session":
            return new globalThis.Response(null, { status: 401 });
          case "/api/browser/setup":
            return new globalThis.Response(null, { status: 404 });
          case "/api/browser/auth/owlauth/config":
            return globalThis.Response.json({
              providers,
              email_proof_modes: [],
            });
          case "/api/browser/auth/owlauth/login":
            return start(request);
          default:
            throw new Error(`Unexpected request: ${request.url}`);
        }
      },
    },
    { dom },
  );
  const { Login } = await vite.ssrLoadModule("/src/pages/Auth.tsx");
  const { LocaleProvider } = await vite.ssrLoadModule("/src/i18n/provider.tsx");
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  client.setQueryData(accountKey("owlauth-config", "config"), {
    providers,
    email_proof_modes: [],
  });
  const render = (path) =>
    root.render(
      h(
        QueryClientProvider,
        { client },
        h(
          MemoryRouter,
          { initialEntries: [path] },
          h(LocaleProvider, null, h(Login, { capabilities })),
        ),
      ),
    );
  await act(() => render(entry));
  return {
    dom,
    root,
    client,
    render,
    url,
    historyState,
    replaceState,
    showPage(persisted) {
      const event = new globalThis.Event("pageshow");
      Object.defineProperty(event, "persisted", { value: persisted });
      events.dispatchEvent(event);
    },
  };
}

for (const [code, locale, expected] of [
  ["cancelled", "en", "Sign-in was cancelled. Choose a method to try again."],
  ["unavailable", "zh", "登录服务暂时不可用，请稍后重试。"],
  ["expired", "en", "Sign-in timed out. Please try again."],
  ["expired", "zh", "登录已超时，请重新登录。"],
  ["failed", "en", "We couldn’t complete sign-in. Please try again."],
  ["provider_error", "en", null],
]) {
  test(`login consumes the ${code} callback error once`, async (t) => {
    const entry = `/login?return_to=%2Finbox&auth_error=${code}&flag=one&flag=two#keep`;
    const { dom, root, client, render, url, historyState, replaceState } =
      await mountLogin(t, entry, { locale });
    try {
      const notice = () =>
        dom
          .findAll(
            dom.container,
            (node) => node.getAttribute?.("role") === "status",
          )
          .find((node) => node.getAttribute("class") === "auth-callback-notice")
          ?.textContent ?? null;
      assert.equal(notice(), expected);
      assert.equal(
        url.pathname + url.search + url.hash,
        "/login?return_to=%2Finbox&flag=one&flag=two#keep",
      );
      assert.equal(replaceState.mock.callCount(), 1);
      assert.equal(replaceState.mock.calls[0].arguments[0], historyState);

      // Re-mount from the replaced entry, as on refresh.
      await act(() => root.render(null));
      await act(() => render(url.pathname + url.search + url.hash));
      assert.equal(notice(), null);
      assert.equal(replaceState.mock.callCount(), 1);
    } finally {
      await act(() => root.unmount());
      client.clear();
    }
  });
}

for (const { key, display_name: provider } of providers) {
  test(
    `${provider} stays pending through navigation and can retry after bfcache restore`,
    { timeout: 15_000 },
    async (t) => {
      const reply = Promise.withResolvers();
      const navigation = Promise.withResolvers();
      const requestStarted = Promise.withResolvers();
      const hostedUrl = "https://auth.example.test/auth/interactions/test";
      const start = (request) => {
        requestStarted.resolve(request.json());
        return reply.promise;
      };
      const { dom, root, client, showPage } = await mountLogin(t, "/login", {
        start,
        assign: navigation.resolve,
      });
      const buttons = () =>
        dom.findAll(
          dom.container,
          (node) =>
            node.nodeName === "BUTTON" &&
            node.getAttribute("class")?.includes("auth-provider"),
        );
      const selected = () =>
        buttons().find((button) => button.textContent.includes(provider));
      const pending = () => {
        assert.equal(selected().getAttribute("aria-busy"), "true");
        assert.match(selected().textContent, /Continuing to /);
        assert.ok(buttons().every((button) => button.disabled));
      };
      try {
        await act(() => dom.reactProps(selected()).onClick());
        assert.equal((await requestStarted.promise).provider_key, key);
        pending();
        await act(() => showPage(false));
        pending();
        await act(async () => {
          reply.resolve(globalThis.Response.json({ hosted_url: hostedUrl }));
          assert.equal(await navigation.promise, hostedUrl);
        });
        pending();
        await act(() => showPage(true));
        assert.ok(buttons().every((button) => !button.disabled));
        assert.notEqual(selected().getAttribute("aria-busy"), "true");
        assert.equal(selected().textContent, `Sign in with ${provider}`);
      } finally {
        await act(() => root.unmount());
        client.clear();
      }
    },
  );
}
