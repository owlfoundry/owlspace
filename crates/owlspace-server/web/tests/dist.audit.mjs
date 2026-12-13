import assert from "node:assert/strict";
import { Buffer } from "node:buffer";
import { createHash } from "node:crypto";
import { readdir, readFile } from "node:fs/promises";
import { test } from "node:test";
import { URL } from "node:url";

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

test("PWA worker presents reminders only", async () => {
  const worker = await text(dist, "sw.js");
  assert.match(worker, /addEventListener\(["']push["']/);
  assert.match(worker, /addEventListener\(["']notificationclick["']/);
  assert.doesNotMatch(
    worker,
    /addEventListener\(["']fetch["']|\bonfetch\b|\b(?:caches|CacheStorage)\b/,
  );
});
