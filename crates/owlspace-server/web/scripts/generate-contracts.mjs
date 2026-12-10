import { mkdir, readFile, rename, rm, writeFile } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

import openapiTS, { astToString } from "openapi-typescript";

const packageRoot = path.resolve(
  path.dirname(fileURLToPath(import.meta.url)),
  "..",
);
const repositoryRoot = path.resolve(packageRoot, "../../..");
const inputPath =
  process.env.OWLSPACE_BROWSER_OPENAPI ??
  path.join(repositoryRoot, "target/openapi/browser.json");
const outputPath = path.join(packageRoot, "src/generated/browser-api.ts");

function parseMode(args) {
  const isWrite = args.includes("--write");
  const isCheck = args.includes("--check");
  if (isWrite === isCheck) {
    throw new Error("Usage: generate-contracts.mjs (--write | --check)");
  }
  return isWrite ? "write" : "check";
}

function validateBrowserDocument(document) {
  if (
    typeof document !== "object" ||
    document === null ||
    typeof document.openapi !== "string" ||
    !document.openapi.startsWith("3.1.") ||
    typeof document.paths !== "object" ||
    document.paths === null
  ) {
    throw new Error(`${inputPath} is not a valid OpenAPI 3.1 document`);
  }
  if (document["x-owlspace-plane"] !== "browser") {
    throw new Error(
      `${inputPath} declares plane ${String(document["x-owlspace-plane"])}, expected "browser"`,
    );
  }
  for (const route of Object.keys(document.paths)) {
    if (route.startsWith("/internal/") || route.startsWith("/api/machine/")) {
      throw new Error(
        `${inputPath} leaks non-browser route into PWA contract: ${route}`,
      );
    }
  }
}

const mode = parseMode(process.argv.slice(2));
const raw = await readFile(inputPath, "utf8");
validateBrowserDocument(JSON.parse(raw));

const ast = await openapiTS(pathToFileURL(inputPath), {
  alphabetize: true,
  defaultNonNullable: false,
});
const generated = `/**\n * Generated from target/openapi/browser.json by openapi-typescript.\n * Do not edit by hand — run \`make contracts\`.\n */\n\n${astToString(ast).replaceAll("\r\n", "\n").trimStart()}`;

const current = await readFile(outputPath, "utf8").catch(() => "");
if (current === generated) {
  console.log("Generated Browser PWA contracts are current.");
  process.exit(0);
}

if (mode === "check") {
  throw new Error(
    `Generated contract drift detected in ${path.relative(repositoryRoot, outputPath)}. Run \`make contracts\`.`,
  );
}

await mkdir(path.dirname(outputPath), { recursive: true });
const temporary = `${outputPath}.tmp`;
await writeFile(temporary, generated, "utf8");
await rename(temporary, outputPath);
await rm(temporary, { force: true });
console.log(`Updated ${path.relative(repositoryRoot, outputPath)}.`);
