import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { test } from "node:test";
import { URL } from "node:url";
import { runInNewContext } from "node:vm";
import { act, createElement as h } from "react";
import { lifecycleHarness } from "./lifecycle-harness.mjs";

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
      assert.equal(documentElement.lang, expected === "zh" ? "zh-Hans" : "en");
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
