import { Buffer } from "node:buffer";
import { createHash } from "node:crypto";
import { lstatSync, renameSync } from "node:fs";
import {
  mkdtemp,
  readdir,
  readFile,
  rm,
  rmdir,
  writeFile,
} from "node:fs/promises";
import { join } from "node:path";
import { URL, fileURLToPath } from "node:url";

const manifestName = "SHA256SUMS";

async function tree(root, prefix = "") {
  const entries = new Map();
  for (const entry of await readdir(join(root, prefix), {
    withFileTypes: true,
  })) {
    const path = prefix + entry.name;
    if (entry.isDirectory()) {
      entries.set(path, "directory");
      for (const [name, kind] of await tree(root, `${path}/`)) {
        entries.set(name, kind);
      }
    } else {
      entries.set(path, entry.isFile() ? "file" : "unsupported");
    }
  }
  return entries;
}

async function sameTree(staged, dist, stagedEntries) {
  const current = await tree(dist);
  if (current.size !== stagedEntries.size) return false;
  for (const [path, kind] of stagedEntries) {
    if (current.get(path) !== kind) return false;
    if (kind === "file") {
      const bytes = await readFile(join(staged, path));
      if (!bytes.equals(await readFile(join(dist, path)))) return false;
    }
  }
  return true;
}

// All paths share a filesystem. Publish only a complete, checksummed tree.
export async function publishDist(staging, dist) {
  const staged = join(staging, "dist");
  const previous = join(staging, "previous");
  const entries = await tree(staged);
  if (
    entries.has(manifestName) ||
    [...entries.values()].includes("unsupported")
  ) {
    throw new Error("Unexpected entry in staged PWA dist");
  }
  const paths = [...entries.keys()]
    .filter((path) => entries.get(path) === "file")
    .sort((a, b) => Buffer.compare(Buffer.from(a), Buffer.from(b)));
  const lines = await Promise.all(
    paths.map(async (path) => {
      const bytes = await readFile(join(staged, path));
      return `${createHash("sha256").update(bytes).digest("hex")}  ${path}\n`;
    }),
  );
  await writeFile(join(staged, manifestName), lines.join(""));
  entries.set(manifestName, "file");

  const current = lstatSync(dist, { throwIfNoEntry: false });
  if (current && !current.isDirectory()) {
    throw new Error(`Expected a real PWA directory: ${dist}`);
  }
  if (current && (await sameTree(staged, dist, entries))) return false;

  // Portable rename cannot replace a non-empty directory. Keep the old tree
  // until the staged tree is installed, and restore it if publication fails.
  if (current) renameSync(dist, previous);
  try {
    renameSync(staged, dist);
  } catch (error) {
    if (current) renameSync(previous, dist);
    throw error;
  }
  if (current) await rm(previous, { recursive: true });
  return true;
}

async function buildDist() {
  const root = fileURLToPath(new URL("../", import.meta.url));
  const staging = await mkdtemp(join(root, ".dist-"));
  const staged = join(staging, "dist");
  try {
    const { build } = await import("vite");
    await build({ root, build: { outDir: staged } });
    const changed = await publishDist(staging, join(root, "dist"));
    console.log(changed ? "PWA dist updated" : "PWA dist unchanged");
  } finally {
    await rm(staged, { recursive: true, force: true });
    // Leave the previous tree recoverable if both publication and rollback fail.
    if ((await readdir(staging)).length === 0) await rmdir(staging);
  }
}

if (process.argv[1] === fileURLToPath(import.meta.url)) await buildDist();
