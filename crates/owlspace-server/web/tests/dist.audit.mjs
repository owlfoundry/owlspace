import assert from "node:assert/strict";
import { Buffer } from "node:buffer";
import { createHash } from "node:crypto";
import { readdir, readFile } from "node:fs/promises";
import { test } from "node:test";
import { URL } from "node:url";
import { runInNewContext } from "node:vm";

const dist = new URL("../dist/", import.meta.url);

async function files(root, prefix = "") {
  const entries = await readdir(new URL(prefix, root), { withFileTypes: true });
  const names = await Promise.all(
    entries.map((entry) => {
      const name = `${prefix}${entry.name}`;
      if (entry.isDirectory()) return files(root, `${name}/`);
      assert.ok(entry.isFile(), `Unexpected filesystem entry ${name}`);
      return [name];
    }),
  );
  return names
    .flat()
    .sort((left, right) =>
      Buffer.compare(Buffer.from(left), Buffer.from(right)),
    );
}

async function text(root, name) {
  return readFile(new URL(name, root), "utf8");
}

test("dist contains exactly the files and digests listed in SHA256SUMS", async () => {
  const paths = (await files(dist)).filter((name) => name !== "SHA256SUMS");
  assert.ok(paths.includes("index.html") && paths.includes("sw.js"));
  const computed = await Promise.all(
    paths.map(
      async (name) =>
        `${createHash("sha256")
          .update(await readFile(new URL(name, dist)))
          .digest("hex")}  ${name}\n`,
    ),
  );
  assert.equal(await text(dist, "SHA256SUMS"), computed.join(""));
});

test("PWA markup and resources have no inline CSS/script or inlined asset URLs", async () => {
  for (const name of (await files(dist)).filter((path) =>
    /\.(?:html|css|js|svg)$/.test(path),
  )) {
    const source = await text(dist, name);
    // React's renderer contains an escaped, empty script sentinel string used
    // only when creating an inert script DOM node. It is not an inline script.
    const markup = name.endsWith(".js")
      ? source.replaceAll(String.raw`<script><\/script>`, "")
      : source;
    const violation = markup.match(
      /<style\b|<[^>]+\sstyle\s*=|<script\b(?![^>]*\ssrc\s*=)|(?:url\(\s*|(?:src|href)\s*=\s*['"]|['"`])(?:data:[a-z\d/+=.;_-]*,|blob:(?:https?:|null\/))/i,
    );
    assert.equal(
      violation?.[0],
      undefined,
      `Inline or non-origin asset in ${name}`,
    );
  }
});

async function loadWorker({
  windows = [],
  languages = ["en"],
  preferences = new Map(),
} = {}) {
  const events = new Map();
  const calls = [];
  const scope = "https://owlspace.test/nested/app/";
  const forbidden = () =>
    assert.fail(
      "The reminder worker must not access Cache Storage or intercept fetches",
    );
  const self = {
    addEventListener(name, listener) {
      assert.equal(events.has(name), false);
      events.set(name, listener);
    },
    set onfetch(_) {
      forbidden();
    },
    get caches() {
      return forbidden();
    },
    navigator: { languages },
    registration: {
      scope,
      showNotification: async (title, options) =>
        calls.push([
          "notification",
          title,
          JSON.parse(JSON.stringify(options)),
        ]),
    },
    clients: {
      claim: async () => calls.push(["claim"]),
      matchAll: async (options) => {
        assert.equal(options.type, "window");
        return windows;
      },
      openWindow: async (url) => calls.push(["open", url]),
    },
    clearTimeout: globalThis.clearTimeout,
    setTimeout: globalThis.setTimeout,
    MessageChannel: class {
      port1 = { close() {} };
      port2 = { postMessage: (data) => this.port1.onmessage({ data }) };
    },
    indexedDB: {
      open(_name, version) {
        assert.equal(version, 1);
        const open = {
          result: {
            close() {},
            transaction(name, mode) {
              assert.equal(name, "notification-locale");
              const emit = (result) => {
                globalThis.queueMicrotask(() => transaction.oncomplete());
                return { result };
              };
              const transaction = {
                objectStore() {
                  return {
                    get: (key) => {
                      assert.equal(mode, "readonly");
                      return emit(preferences.get(key));
                    },
                    put: (value, key) => {
                      assert.equal(mode, "readwrite");
                      preferences.set(key, value);
                      return emit(key);
                    },
                    delete: (key) => {
                      assert.equal(mode, "readwrite");
                      preferences.delete(key);
                      return emit(undefined);
                    },
                  };
                },
              };
              return transaction;
            },
          },
        };
        globalThis.queueMicrotask(() => open.onsuccess());
        return open;
      },
    },
  };
  const globals = { self, URL };
  for (const key of ["caches", "CacheStorage"])
    Object.defineProperty(globals, key, { get: forbidden });
  runInNewContext(await text(dist, "sw.js"), globals);
  async function dispatch(name, event = {}) {
    let task;
    const listener = events.get(name);
    assert.ok(listener, `Worker did not register ${name}`);
    listener({
      ...event,
      waitUntil(result) {
        task = result;
      },
    });
    await task;
  }
  return { calls, events, scope, dispatch };
}

test("PWA worker registers only reminder listeners and navigates the scoped Inbox", async () => {
  const navigated = [];
  const window = {
    url: "https://owlspace.test/nested/app/boards",
    focus: async () => navigated.push("focus"),
    navigate: async (url) => navigated.push(url),
  };
  const worker = await loadWorker({ windows: [window] });
  assert.deepEqual([...worker.events.keys()].sort(), [
    "activate",
    "message",
    "notificationclick",
    "push",
  ]);
  await worker.dispatch("activate");
  assert.deepEqual(worker.calls, [["claim"]]);
  let closed = 0;
  await worker.dispatch("notificationclick", {
    notification: {
      close() {
        closed++;
      },
    },
  });
  assert.equal(closed, 1);
  assert.deepEqual(navigated, ["focus", `${worker.scope}inbox`]);
  const onlyOtherApp = await loadWorker({
    windows: [{ url: "https://owlspace.test/unrelated/" }],
  });
  await onlyOtherApp.dispatch("notificationclick", {
    notification: { close() {} },
  });
  assert.deepEqual(onlyOtherApp.calls, [["open", `${worker.scope}inbox`]]);
});

test("PWA push ignores private payload fields and persists only a scoped locale preference", async () => {
  const preferences = new Map();
  const options = { preferences, languages: ["en", "zh-CN"] };
  const worker = await loadWorker(options);
  const tag = "a".repeat(64);
  const details = {
    body: "private message",
    title: "private title",
    room: "private room",
  };
  const locale = (value, source) =>
    worker.dispatch("message", {
      data: { type: "owlspace:notification-locale", locale: value, ...details },
      source: { url: source },
    });
  await locale("zh", "https://owlspace.test/outside");
  assert.equal(preferences.size, 0);
  await locale("zh", `${worker.scope}boards`);
  assert.deepEqual([...preferences], [[worker.scope, "zh"]]);
  const restarted = await loadWorker(options);
  await restarted.dispatch("push", {
    data: { json: () => ({ tag, ...details }) },
  });
  assert.deepEqual(restarted.calls, [
    [
      "notification",
      "OwlSpace",
      { body: "你有一条新动态。打开收件箱查看。", tag },
    ],
  ]);
  await locale("system", `${worker.scope}boards`);
  assert.equal(preferences.size, 0);
  await worker.dispatch("push", {
    data: { json: () => ({ tag: "invalid", ...details }) },
  });
  assert.deepEqual(worker.calls, [
    [
      "notification",
      "OwlSpace",
      {
        body: "You have a new update. Open your inbox to see it.",
        tag: "owlspace-inbox-reminder",
      },
    ],
  ]);
});

test("PWA push defers to an Inbox refresh only when a focused client confirms it", async () => {
  let message;
  const worker = await loadWorker({
    windows: [
      {
        focused: true,
        visibilityState: "visible",
        postMessage(value, [port]) {
          message = value;
          port.postMessage("refreshed");
        },
      },
    ],
  });
  await worker.dispatch("push", {
    data: { json: () => ({ tag: "a".repeat(64) }) },
  });
  assert.equal(message, "owlspace:refresh-inbox");
  assert.deepEqual(worker.calls, []);
});

test("install metadata preserves relative asset order and serves the launcher icons", async () => {
  const index = await text(dist, "index.html");
  assert.match(index, /viewport-fit=cover, interactive-widget=resizes-content/);
  assert.match(
    index,
    /<meta name="theme-color" content="#f4eee4"[^>]*>\s*<script[^>]*src="\.\/theme-init\.js"/,
  );
  assert.match(
    index.match(/<head>[\s\S]*?<\/head>/)[0].match(/<[^>]+="\.\/[^>]*>/)[0],
    /theme-init\.js/,
  );
  assert.match(
    index,
    /<link\s+rel="apple-touch-icon"\s+sizes="180x180"\s+href="\.\/apple-touch-icon\.png"/,
  );
  assert.match(
    index,
    /<link rel="manifest" href="\.\/manifest\.webmanifest"\s*\/?\s*>/,
  );
  for (const [name, size, colorType] of [
    ["apple-touch-icon.png", 180, 2],
    ["icon-192.png", 192, 6],
    ["icon-512.png", 512, 6],
    ["icon-maskable-512.png", 512, 2],
  ]) {
    const png = await readFile(new URL(name, dist));
    assert.equal(png.subarray(0, 8).toString("hex"), "89504e470d0a1a0a", name);
    assert.equal(png.subarray(12, 16).toString(), "IHDR", name);
    assert.deepEqual(
      [png.readUInt32BE(16), png.readUInt32BE(20)],
      [size, size],
      name,
    );
    assert.equal(png[25], colorType, `${name}: PNG color type`);
  }
});

test("pre-paint theme colors match the exact light and dark CSS tokens", async () => {
  const source = await text(dist, "theme-init.js");
  const tokens = await text(
    new URL("../src/styles/", import.meta.url),
    "tokens.css",
  );
  for (const theme of ["light", "dark"]) {
    const vars = tokens.split(`color-scheme: ${theme};`)[1].split("}")[0];
    for (const desktop of [false, true]) {
      const root = { dataset: {} };
      const meta = {};
      runInNewContext(source, {
        localStorage: { getItem: () => null },
        matchMedia: (query) => ({
          matches: query.includes("960px") ? desktop : theme === "dark",
        }),
        document: { documentElement: root, querySelector: () => meta },
      });
      const token = desktop ? "shell" : "surface";
      assert.equal(root.dataset.theme, theme);
      assert.equal(
        meta.content,
        vars.match(new RegExp(`--owl-${token}: (#[0-9a-f]{6});`))[1],
      );
    }
  }
});

test("entry JS chunk stays under 300 KB and locale catalogs split into separate lazy chunks", async () => {
  const indexHtml = await text(dist, "index.html");
  const entryMatch = indexHtml.match(
    /<script\s+type="module"\s+crossorigin\s+src="\.\/(assets\/index-[^"]+\.js)"/,
  );
  assert.ok(entryMatch, "Could not locate entry module script in index.html");
  const entryPath = entryMatch[1];
  const entryBytes = await readFile(new URL(entryPath, dist));
  assert.ok(
    entryBytes.byteLength < 300 * 1024,
    `Expected entry chunk ${entryPath} (${entryBytes.byteLength} bytes) to be < 300 KB`,
  );

  const assetPaths = (await files(dist)).filter((name) =>
    name.startsWith("assets/"),
  );
  assert.ok(
    assetPaths.some((name) => /^assets\/en-[^/]+\.js$/.test(name)),
    "Expected lazy English catalog chunk assets/en-*.js",
  );
  assert.ok(
    assetPaths.some((name) => /^assets\/zh-[^/]+\.js$/.test(name)),
    "Expected lazy Chinese catalog chunk assets/zh-*.js",
  );
  assert.doesNotMatch(
    indexHtml,
    /assets\/(?:en|zh)-[^"']+\.js/,
    "index.html must not statically preload locale catalogs",
  );
  const entryText = entryBytes.toString("utf8");
  assert.doesNotMatch(entryText, /本工作区暂未另建订阅/);
  assert.doesNotMatch(
    entryText,
    /No workspace-specific webhooks registered yet/,
  );
});
