import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { test } from "node:test";
import { setTimeout } from "node:timers/promises";
import { URL } from "node:url";
import { runInNewContext } from "node:vm";
import { act, createElement as h } from "react";
import { QueryClientProvider } from "@tanstack/react-query";
import { lifecycleHarness } from "./lifecycle-harness.mjs";
import { createTestDom } from "./test-dom.mjs";

const themeInit = await readFile(
  new URL("../public/theme-init.js", import.meta.url),
  "utf8",
);

function previewTheme(localStorage, matchMedia) {
  const documentElement = { dataset: {} };
  runInNewContext(themeInit, {
    document: { documentElement, querySelector: () => ({}) },
    localStorage,
    matchMedia,
  });
  return documentElement.dataset.theme;
}

test("pre-paint and React themes inherit the site only without a PWA preference", async (t) => {
  const values = new Map();
  const localStorage = { getItem: (key) => values.get(key) ?? null };
  const documentElement = { dataset: {}, toggleAttribute() {} };
  const matchMedia = () => ({
    matches: false,
    addEventListener() {},
    removeEventListener() {},
  });
  const { vite, root } = await lifecycleHarness(t, {
    localStorage,
    matchMedia,
    getComputedStyle: () => ({ getPropertyValue: () => "" }),
  });
  Object.assign(globalThis.document, {
    documentElement,
    querySelector: () => null,
  });
  Object.assign(globalThis.window, { navigator: {}, matchMedia });
  const { ThemeProvider } = await vite.ssrLoadModule("/src/theme.tsx");
  try {
    for (const [stored, site, expected] of [
      [null, "dark", "dark"],
      ["light", "dark", "light"],
      ["system", "dark", "light"],
      [null, "invalid", "light"],
    ]) {
      values.set("owlspace.theme", stored);
      values.set("owlspace-theme", site);
      await act(() =>
        root.render(h(ThemeProvider, { key: `${stored}:${site}` })),
      );
      assert.equal(documentElement.dataset.theme, expected);
      assert.equal(previewTheme(localStorage, matchMedia), expected);
    }
  } finally {
    await act(() => root.unmount());
  }
});

test("locale inherits site language on first visit and remembers an explicit System choice", async (t) => {
  const values = new Map();
  let preference;
  let setPreference;
  const { vite, root } = await lifecycleHarness(t, {
    navigator: { languages: ["en-US"] },
    localStorage: {
      getItem: (key) => values.get(key) ?? null,
      setItem: (key, value) => values.set(key, value),
    },
  });
  const documentElement = {};
  globalThis.document.documentElement = documentElement;
  const { initializeLocale, LocaleProvider, useLocale } =
    await vite.ssrLoadModule("/src/i18n/provider.tsx");
  function Probe() {
    ({ preference, setPreference } = useLocale());
    return null;
  }
  async function render(key) {
    await act(() => root.render(h(LocaleProvider, { key }, h(Probe))));
  }
  try {
    for (const [stored, site, expected] of [
      [null, "zh", "zh"],
      [null, "zh-tw", "zh"],
      [null, "en", "en"],
      [null, "unknown", "system"],
      ["en", "zh", "en"],
      ["zh", "en", "zh"],
    ]) {
      values.set("owlspace.locale", stored);
      values.set("owlspace-locale", site);
      initializeLocale();
      assert.equal(documentElement.lang, expected === "zh" ? "zh-CN" : "en");
      await render(`${stored}:${site}`);
      assert.equal(preference, expected);
    }
    values.delete("owlspace.locale");
    values.set("owlspace-locale", "zh");
    await render("before-system");
    await act(() => setPreference("system"));
    assert.equal(values.get("owlspace.locale"), "system");
    await render("after-system");
    assert.equal(preference, "system");
    assert.equal(documentElement.lang, "en");
  } finally {
    await act(() => root.unmount());
  }
});

test("locale changes refresh embedded and standalone discovery with the active request language", async (t) => {
  const { Response } = globalThis;
  const dom = createTestDom();
  const sessionPath = "/api/browser/auth/session";
  const capabilitiesPath = "/api/browser/capabilities";
  const requests = [];
  let signedIn = true;
  let heldSession;
  let failSession = false;
  const { vite, root } = await lifecycleHarness(
    t,
    {
      navigator: { languages: ["en-US"], userAgent: "OwlSpace test" },
      fetch: async (request) => {
        const path = new URL(request.url).pathname;
        const locale = request.headers.get("Accept-Language");
        requests.push([path, locale]);
        const capabilities = {
          surfaces: [
            {
              label: locale === "zh-CN" ? "示例" : "Example",
              badge: locale === "zh-CN" ? "新" : "New",
            },
          ],
        };
        if (path === sessionPath) {
          if (heldSession && locale === "en") {
            heldSession.signal = request.signal;
            return heldSession.promise;
          }
          if (failSession) return new Response(null, { status: 503 });
          if (!signedIn) return new Response(null, { status: 401 });
          return Response.json({
            account_id: "account",
            csrf_token: "proof",
            organizations: [],
            capabilities,
          });
        }
        assert.equal(path, capabilitiesPath);
        return Response.json(capabilities);
      },
    },
    { dom },
  );
  const {
    queryClient,
    clearIdentity,
    useSession,
    useCapabilities,
    refreshLocalizedDiscovery,
  } = await vite.ssrLoadModule("/src/api/session.ts");
  const { initializeLocale, LocaleProvider, useLocale } =
    await vite.ssrLoadModule("/src/i18n/provider.tsx");
  initializeLocale();
  let session;
  let sessionError;
  let capabilities;
  let setPreference;
  let refresh;
  function Probe() {
    ({ setPreference } = useLocale());
    const current = useSession();
    session = current.data;
    sessionError = current.error;
    capabilities = useCapabilities(
      session === undefined ? undefined : session !== null,
    ).data;
    return null;
  }
  async function observe(check) {
    for (let i = 0; i < 100 && !check(); i++)
      await act(async () => {
        await setTimeout(1);
      });
    assert.ok(check(), JSON.stringify({ session, capabilities, requests }));
  }

  try {
    await act(() =>
      root.render(
        h(
          QueryClientProvider,
          { client: queryClient },
          h(
            LocaleProvider,
            {
              onLocaleChange: () => {
                refresh = refreshLocalizedDiscovery();
              },
            },
            h(Probe),
          ),
        ),
      ),
    );
    await observe(() => capabilities?.surfaces[0].label === "Example");
    assert.deepEqual(requests.splice(0), [[sessionPath, "en"]]);

    await act(() => setPreference("zh"));
    await observe(() => dom.document.documentElement.lang === "zh-CN");
    await act(() => refresh);
    await observe(() => capabilities?.surfaces[0].label === "示例");
    assert.equal(capabilities.surfaces[0].badge, "新");
    assert.deepEqual(session.capabilities, capabilities);
    assert.deepEqual(requests.splice(0), [[sessionPath, "zh-CN"]]);

    signedIn = false;
    await act(() => clearIdentity(false));
    await observe(
      () => session === null && capabilities?.surfaces[0].label === "示例",
    );
    assert.deepEqual(requests.splice(0), [
      [sessionPath, "zh-CN"],
      [capabilitiesPath, "zh-CN"],
    ]);
    await act(() => setPreference("en"));
    await act(() => refresh);
    await observe(() => capabilities?.surfaces[0].label === "Example");
    assert.deepEqual(requests, [[capabilitiesPath, "en"]]);

    // An in-flight authority read may have other waiters. Let it settle, then
    // report any replacement failure through the observed session query.
    heldSession = Promise.withResolvers();
    await act(() => clearIdentity(false));
    await observe(() => heldSession.signal);
    failSession = true;
    await act(() => setPreference("zh"));
    await observe(() => dom.document.documentElement.lang === "zh-CN");
    assert.equal(heldSession.signal.aborted, false);
    await act(() => heldSession.resolve(new Response(null, { status: 502 })));
    await act(() => refresh);
    await observe(() => sessionError?.status === 503);
    assert.equal(session, undefined);
  } finally {
    await act(() => root.unmount());
    queryClient.clear();
  }
});
