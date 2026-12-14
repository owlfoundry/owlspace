import { Buffer } from "node:buffer";
import { createHash } from "node:crypto";
import { readdir, readFile, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { URL, fileURLToPath } from "node:url";

const dist = fileURLToPath(new URL("../dist/", import.meta.url));
const manifestName = "SHA256SUMS";
async function files(prefix = "") {
  const result = [];
  for (const entry of await readdir(join(dist, prefix), {
    withFileTypes: true,
  })) {
    const path = prefix + entry.name;
    if (path === manifestName) continue;
    if (entry.isDirectory()) result.push(...(await files(`${path}/`)));
    else if (entry.isFile()) result.push(path);
    else throw new Error(`Unsupported dist entry: ${path}`);
  }
  return result;
}
const paths = (await files()).sort((a, b) =>
  Buffer.compare(Buffer.from(a), Buffer.from(b)),
);
const lines = await Promise.all(
  paths.map(async (path) => {
    const bytes = await readFile(join(dist, path));
    return `${createHash("sha256").update(bytes).digest("hex")}  ${path}\n`;
  }),
);
await writeFile(join(dist, manifestName), lines.join(""));
