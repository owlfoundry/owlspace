import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import {
  mkdtemp,
  mkdir,
  readFile,
  readdir,
  rm,
  stat,
  utimes,
  writeFile,
} from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { publishDist } from "../scripts/hash-dist.mjs";

test("publishes complete PWA trees and leaves byte-identical rebuilds untouched", async (t) => {
  const root = await mkdtemp(join(tmpdir(), "owlspace-dist-"));
  t.after(() => rm(root, { recursive: true, force: true }));
  const dist = join(root, "dist");
  const stage = async (name, contents) => {
    const staging = join(root, name);
    await mkdir(join(staging, "dist", "assets"), { recursive: true });
    await writeFile(join(staging, "dist", "assets", "index.js"), contents);
    return staging;
  };
  const first = await stage("first", "original");
  const source = await stat(join(first, "dist"));
  assert.equal(await publishDist(first, dist), true);
  // Moving the directory, rather than copying files into the live tree, retains its identity.
  assert.equal((await stat(dist)).ino, source.ino);
  const script = join(dist, "assets", "index.js");
  const manifest = join(dist, "SHA256SUMS");
  const paths = [dist, join(dist, "assets"), script, manifest];
  const old = new Date("2020-01-01T00:00:00Z");
  for (const path of paths) await utimes(path, old, old);
  assert.equal(
    await publishDist(await stage("identical", "original"), dist),
    false,
  );
  for (const path of paths)
    assert.equal((await stat(path)).mtimeMs, old.getTime());

  // A stale file or directory must not survive even when all manifest entries still match.
  await writeFile(join(dist, "stale.js"), "stale");
  await mkdir(join(dist, "stale-empty-dir"));
  assert.equal(await publishDist(await stage("clean", "original"), dist), true);
  assert.deepEqual((await readdir(dist)).sort(), ["SHA256SUMS", "assets"]);

  // An unchanged manifest must not mask changed bytes in the existing dist.
  await writeFile(script, "tampered");
  assert.equal(
    await publishDist(await stage("repair", "original"), dist),
    true,
  );
  assert.equal(await readFile(script, "utf8"), "original");
  const changed = await stage("changed", "updated");
  const replacement = await stat(join(changed, "dist"));
  assert.equal(await publishDist(changed, dist), true);
  assert.equal((await stat(dist)).ino, replacement.ino);
  assert.equal(await readFile(script, "utf8"), "updated");
  assert.equal(
    await readFile(manifest, "utf8"),
    `${createHash("sha256").update("updated").digest("hex")}  assets/index.js\n`,
  );
  assert.deepEqual(await readdir(changed), []);
});
