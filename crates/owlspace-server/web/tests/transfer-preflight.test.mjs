import assert from "node:assert/strict";
import { File } from "node:buffer";
import { createHash } from "node:crypto";
import test from "node:test";
import { droppedFiles, uniqueFilePaths } from "../src/api/file-paths.ts";
import {
  checkPagePlan,
  droppedPageFiles,
  initialPublishTtl,
  pageManifestDigest,
} from "../src/api/page-preflight.ts";

const limits = { max_page_files: 3, max_file_size_bytes: 42 };
const file = (path, bytes = 1) => ({ path, bytes });

test("local and committed preflight use the same filtering and portable paths", () => {
  const plan = checkPagePlan(
    [
      file("index.html", 16),
      file("app/é.css", 9),
      file(".DS_Store", 300),
      file("node_modules/ignored.js"),
      file("node_modules/dependency/fixtures/private.pem"),
      file("node_modules/.aws/credentials"),
      file("app/styles.css.map"),
    ],
    true,
    limits,
  );
  assert.equal(plan.bytes, 25);
  assert.equal(plan.entries.length, 2);
  assert.deepEqual(plan.skipped, [
    ".DS_Store",
    "app/styles.css.map",
    "node_modules",
  ]);
  assert.throws(() => checkPagePlan([file("nested/index.html")], true, limits));
  for (const path of [
    "nested/.env.sample",
    ".git/config",
    "keys/private.PEM",
    "nested/.aws/credentials",
    ".git/node_modules/private.pem",
  ])
    assert.throws(() =>
      checkPagePlan([file("index.html"), file(path)], true, limits),
    );
  assert.throws(() =>
    checkPagePlan([file("guide.md", 8 * 1024 * 1024 + 1)], false, {
      ...limits,
      max_file_size_bytes: 16 * 1024 * 1024,
    }),
  );
  assert.throws(() => uniqueFilePaths(["A/x", "a/y"]));
  assert.throws(() => uniqueFilePaths(["Σ.txt", "ς.txt"]));
  assert.throws(() => uniqueFilePaths(["S/f.txt", "ſ/f.txt"]));
  assert.throws(() => uniqueFilePaths(["café", "cafe\u0301"]));
  assert.throws(() => uniqueFilePaths(["dir", "dir/leaf"]));
  assert.throws(() => uniqueFilePaths(["one/../outside"]));
  assert.throws(() => uniqueFilePaths(["one/COM1.txt"]));
  assert.equal(
    checkPagePlan([file("demo.HTM")], false, limits).kind,
    "website",
  );
});

test("replacement keeps a permitted lifetime and falls back after a plan downgrade", () => {
  const options = [
    { preset: "never", allowed: false },
    { preset: "1d", allowed: true },
    { preset: "7d", allowed: true },
  ];
  assert.equal(initialPublishTtl(options, "7d"), "7d");
  assert.equal(initialPublishTtl(options, "never"), "1d");
  assert.equal(initialPublishTtl(options, "30d"), "1d");
  assert.equal(initialPublishTtl(options.slice(0, 1), "never"), "");
});

test("page digest uses decoded NFC paths, lowercase UUIDs, and Rust's scalar order", async () => {
  const id = "DA451B0B-7292-4ACA-B02F-C798720576FE";
  const lower = id.toLowerCase();
  const entries = [
    ["😀/index.html", id],
    ["\uE000/style.css", id],
    ["cafe\u0301%/hero.png", id],
  ];
  const canonical = [
    ["café%/hero.png", lower],
    ["\uE000/style.css", lower],
    ["😀/index.html", lower],
  ];
  assert.equal(
    await pageManifestDigest(entries),
    createHash("sha256").update(JSON.stringify(canonical)).digest("hex"),
  );
});

test("folder drop reads all Chromium entry batches", async () => {
  const leaf = (index) => ({
    name: `file-${index}.txt`,
    isFile: true,
    file: (resolve) => resolve(new File(["a"], `file-${index}.txt`)),
  });
  const first = Array.from({ length: 100 }, (_, index) => leaf(index));
  const batches = [first, [leaf(100)], []];
  const entry = {
    name: "public",
    isDirectory: true,
    createReader: () => ({
      readEntries: (resolve) => resolve(batches.shift()),
    }),
  };
  const files = await droppedFiles({
    files: [],
    items: [{ kind: "file", webkitGetAsEntry: () => entry }],
  });
  assert.equal(files.length, 101);
  assert.equal(files.at(-1).path, "public/file-100.txt");
});

test("a page drop records ignored directories without reading them and rejects sensitive directories", async () => {
  const directory = (name, ...entries) => ({
    name,
    isDirectory: true,
    createReader: () => {
      if (!entries.length) assert.fail(`Unexpected traversal of ${name}`);
      const batches = [entries, []];
      return { readEntries: (resolve) => resolve(batches.shift()) };
    },
  });
  const transfer = (entry) => ({
    files: [],
    items: [{ kind: "file", webkitGetAsEntry: () => entry }],
  });
  const index = {
    name: "index.html",
    isFile: true,
    file: (resolve) => resolve(new File(["<p>hi</p>"], "index.html")),
  };
  const selection = await droppedPageFiles(
    transfer(
      directory("public", directory("src", directory("node_modules")), index),
    ),
  );
  assert.deepEqual(
    selection.local.map(({ path }) => path),
    ["public/index.html"],
  );
  assert.deepEqual(selection.skipped, ["src/node_modules"]);
  await assert.rejects(
    droppedPageFiles(transfer(directory("public", directory(".git"), index))),
    { key: "validation.pageSensitive" },
  );
});
