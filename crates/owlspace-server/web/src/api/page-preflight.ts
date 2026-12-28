import { ValidationError } from "../i18n/validation-error.ts";
import {
  droppedFiles,
  uniqueFilePaths,
  type PickedFile,
} from "./file-paths.ts";
import type { PageLimits } from "./pages.ts";

const sensitive = new Set([
  ".git",
  ".aws",
  ".ssh",
  ".gnupg",
  ".kube",
  ".docker",
  ".netrc",
  ".npmrc",
  ".pypirc",
  "kubeconfig",
  "id_rsa",
  "id_dsa",
  "id_ecdsa",
  "id_ed25519",
  "credentials",
  "credentials.json",
  "credentials.yml",
  "credentials.yaml",
  "secrets.json",
  "secrets.yml",
  "secrets.yaml",
]);
const sensitiveExtension =
  /\.(?:pem|key|pkcs8|p12|pfx|crt|cer|der|jks|keystore|kdbx)$/;
const ignored = /(?:\.map|~|\.bak|\.backup|\.orig|\.swp|\.swo|\.tmp)$/;

function skipPageName(part: string) {
  const name = part.normalize("NFC").toLowerCase();
  if (
    sensitive.has(name) ||
    name.startsWith(".env") ||
    sensitiveExtension.test(name)
  )
    throw new ValidationError("validation.pageSensitive");
  return (
    name.startsWith(".") ||
    name === "node_modules" ||
    name === "thumbs.db" ||
    ignored.test(name)
  );
}

export async function droppedPageFiles(transfer: DataTransfer) {
  const skipped: string[] = [];
  const local = await droppedFiles(transfer, (path) => {
    const parent = path.lastIndexOf("/");
    const ignore = skipPageName(path.slice(parent + 1));
    if (parent < 0 || !ignore) return true;
    skipped.push(path.slice(path.indexOf("/") + 1));
    return false;
  });
  return { local, skipped };
}

type TtlOption = PageLimits["ttl_options"][number];

export function initialPublishTtl(
  options: readonly TtlOption[],
  previous?: TtlOption["preset"],
) {
  return (
    options.find(({ preset, allowed }) => allowed && preset === previous)
      ?.preset ??
    options.find(({ allowed }) => allowed)?.preset ??
    ""
  );
}

export type PageSourceEntry = { path: string; bytes: number };
export type PagePlan<T> = {
  kind: "markdown" | "website";
  entries: T[];
  skipped: string[];
  bytes: number;
};

export function checkPagePlan<T extends PageSourceEntry>(
  entries: T[],
  directory: boolean,
  limits: { max_page_files: number; max_file_size_bytes: number },
): PagePlan<T> {
  const candidates: T[] = [];
  const skipped = new Set<string>();
  for (const entry of entries) {
    const parts = entry.path.split("/");
    const ignoredAt = parts.findIndex(
      (part) => skipPageName(part) && directory,
    );
    if (ignoredAt < 0) candidates.push(entry);
    else skipped.add(parts.slice(0, ignoredAt + 1).join("/"));
  }
  const paths = uniqueFilePaths(candidates.map((entry) => entry.path));
  const included = candidates.map((entry, index) => ({
    ...entry,
    path: paths[index]!,
  }));
  const kind =
    !directory && /\.md$/i.test(paths[0] ?? "") ? "markdown" : "website";
  if (
    directory
      ? !paths.includes("index.html")
      : paths.length !== 1 ||
        (kind === "website" && !/\.html?$/i.test(paths[0] ?? ""))
  )
    throw new ValidationError(
      directory ? "validation.pageIndex" : "validation.pageSourceType",
    );
  if (paths.length > Math.min(1000, limits.max_page_files))
    throw new ValidationError("validation.pageFileLimit");
  const maximum = Math.min(
    limits.max_file_size_bytes,
    kind === "markdown" ? 8 * 1024 * 1024 : Infinity,
  );
  if (included.some((file) => file.bytes > maximum))
    throw new ValidationError("validation.pageFileSize");
  return {
    entries: included,
    kind,
    skipped: [...skipped].sort(),
    bytes: included.reduce((total, file) => total + file.bytes, 0),
  };
}

export function localPageSelection(files: PickedFile[]) {
  const root = files[0]?.path.split("/")[0] ?? "";
  const directory =
    files.length > 0 && files.every(({ path }) => path.startsWith(`${root}/`));
  if (directory) skipPageName(root);
  return {
    name: directory ? root : (files[0]?.path ?? ""),
    directory,
    entries: files.map(({ file, path }) => ({
      file,
      path: directory ? path.slice(root.length + 1) : path,
      bytes: file.size,
    })),
  };
}

// Match Rust String order (UTF-8 / scalar values), including BMP vs supplementary characters.
function pathOrder(a: string, b: string) {
  const left = Array.from(a);
  const right = Array.from(b);
  for (let i = 0; i < Math.min(left.length, right.length); i++) {
    const order = left[i]!.codePointAt(0)! - right[i]!.codePointAt(0)!;
    if (order) return order;
  }
  return left.length - right.length;
}

export async function pageManifestDigest(
  entries: readonly (readonly [string, string])[],
) {
  const json = JSON.stringify(
    entries
      .map(([path, id]) => [path.normalize("NFC"), id.toLowerCase()] as const)
      .sort(([a], [b]) => pathOrder(a, b)),
  );
  const hash = await crypto.subtle.digest(
    "SHA-256",
    new TextEncoder().encode(json),
  );
  return Array.from(new Uint8Array(hash), (byte) =>
    byte.toString(16).padStart(2, "0"),
  ).join("");
}
