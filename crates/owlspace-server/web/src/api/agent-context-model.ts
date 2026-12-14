import {
  workspaceCapabilities,
  type OrgAuthority,
  type WorkspaceAuthority,
} from "./capabilities.ts";
import type { Schema } from "./session";

export type ContextLayer = Schema<"MemoryScope">;
export type ContextTarget = {
  org: string;
  account: string;
  workspace: string;
  layer: ContextLayer;
};
export const contextTabs = ["instructions", "memory", "skills"] as const;
export type ContextTab = (typeof contextTabs)[number];
export const contextTab = (value: string | null): ContextTab =>
  contextTabs.find((tab) => tab === value) ?? "instructions";

export function agentContextAuthority(
  org: OrgAuthority,
  workspace: WorkspaceAuthority,
  layer: ContextLayer,
) {
  const capabilities = workspaceCapabilities(org, workspace);
  return {
    workspaceShortcut: capabilities.workspaceWrite,
    organizationShortcut: capabilities.organizationAdmin,
    canWrite:
      layer === "organization"
        ? capabilities.organizationWrite
        : layer === "workspace"
          ? capabilities.workspaceWrite
          : capabilities.organizationMember && !org.suspended,
  };
}

const organization = "/api/browser/organizations/{org}";
const workspace = `${organization}/workspaces/{workspace}` as const;
export const instructionRoutes = {
  organization: `${organization}/instructions`,
  workspace: `${workspace}/instructions`,
  personal: `${organization}/personal/instructions`,
} as const;
export const contextRoutes = {
  organization: {
    memories: `${organization}/memories/{scope}/files`,
    memory: `${organization}/memories/{scope}/file`,
    skills: `${organization}/skills`,
    skill: `${organization}/skills/{skill}`,
  },
  workspace: {
    memories: `${workspace}/memories/{scope}/files`,
    memory: `${workspace}/memories/{scope}/file`,
    skills: `${workspace}/skills`,
    skill: `${workspace}/skills/{skill}`,
  },
} as const;
export const contextBase = (layer: ContextLayer) =>
  layer === "workspace" ? "workspace" : "organization";
export const contextQueryKey = (
  { org, account, workspace, layer }: ContextTarget,
  resource: ContextTab,
  id?: string,
) =>
  [
    "agent-context",
    account,
    org,
    layer,
    layer === "workspace" ? workspace : null,
    resource,
    id ?? null,
  ] as const;

const layers = ["organization", "workspace", "personal"] as const;
export const inheritedLayers = (layer: ContextLayer) =>
  layers.slice(0, layers.indexOf(layer));
export function skillOverrides<
  T extends Pick<Schema<"SkillSummary">, "id" | "scope" | "slug">,
>(skills: T[]) {
  const families = new Map<string, T[]>();
  for (const skill of skills) {
    const rows = families.get(skill.slug) ?? [];
    rows.push(skill);
    families.set(skill.slug, rows);
  }
  const result = new Map<string, { winner: T; overridden: T[] }>();
  for (const rows of families.values()) {
    rows.sort((a, b) => layers.indexOf(b.scope) - layers.indexOf(a.scope));
    const winner = rows[0];
    if (!winner) continue;
    for (const row of rows) {
      result.set(row.id, {
        winner,
        overridden: rows.filter(
          ({ scope }) => layers.indexOf(scope) < layers.indexOf(row.scope),
        ),
      });
    }
  }
  return result;
}

export const instructionLimit = (_layer: ContextLayer) => 32_000;
export const memoryLimits = {
  count: 500,
  file: 256 * 1024,
  total: 8 * 1024 * 1024,
  path: 512,
  injected: 16 * 1024,
  summaries: 100,
} as const;
export const skillLimits = {
  count: 100,
  files: 256,
  file: 512 * 1024,
  total: 4 * 1024 * 1024,
  path: 256,
  slug: 64,
  description: 1_024,
} as const;
export const scalarCount = (value: string) => [...value].length;
export const utf8Size = (value: string) =>
  new TextEncoder().encode(value).length;

export function relativePath(value: string, limit: number) {
  return (
    utf8Size(value) <= limit &&
    !/[\\\p{Cc}]/u.test(value) &&
    value
      .split("/")
      .every((part) => part !== "" && part !== "." && part !== "..")
  );
}

type MemoryContents = Pick<Schema<"PutMemoryFile">, "path" | "content">;

export type MemoryWrite = MemoryContents &
  (
    | { create_only: true; expected_revision?: never }
    | { expected_revision: number; create_only?: never }
  );

export function memoryWriteBody(
  value: MemoryContents,
  revision?: number,
): MemoryWrite {
  const { path, content } = value;
  return revision === undefined
    ? { path, content, create_only: true }
    : { path, content, expected_revision: revision };
}

export function isMemorySaveConflict(status: number, code: string | undefined) {
  return (
    status === 409 && (code === "revision_conflict" || code === "memory_exists")
  );
}

export function memoryIssue(
  path: string,
  content: string,
  files: readonly Pick<Schema<"MemoryFileSummary">, "path" | "byte_len">[],
  creating: boolean,
) {
  if (!relativePath(path, memoryLimits.path)) return "memoryPath";
  const old = files.find((file) => file.path === path);
  const bytes = utf8Size(content);
  if (content.includes("\0") || bytes > memoryLimits.file) return "memoryFile";
  if (creating && !old && files.length >= memoryLimits.count)
    return "memoryCount";
  const previous = old?.byte_len ?? 0;
  if (
    (!old || bytes > previous) &&
    files.reduce((sum, file) => sum + file.byte_len, 0) + bytes - previous >
      memoryLimits.total
  )
    return "memoryTotal";
  return undefined;
}

export type SkillFile = { path: string } & (
  { kind: "text"; text: string } | { kind: "binary"; bytes: Uint8Array }
);

export function skillFileFromBytes(path: string, bytes: Uint8Array): SkillFile {
  if (!bytes.includes(0)) {
    try {
      // Keep a leading UTF-8 BOM so editing/repacking does not silently change bytes.
      return {
        path,
        kind: "text",
        text: new TextDecoder("utf-8", { fatal: true, ignoreBOM: true }).decode(
          bytes,
        ),
      };
    } catch {
      /* Illegal UTF-8 is binary. */
    }
  }
  return { path, kind: "binary", bytes };
}

export function readSkillFile(file: Schema<"SkillFileContent">): SkillFile {
  return file.encoding === "base64"
    ? skillFileFromBytes(
        file.path,
        Uint8Array.from(atob(file.content), (char) => char.charCodeAt(0)),
      )
    : { path: file.path, kind: "text", text: file.content };
}

export const skillFileSize = (file: SkillFile) =>
  file.kind === "text" ? utf8Size(file.text) : file.bytes.length;
export const skillPackageSize = (files: readonly SkillFile[]) =>
  files.reduce((sum, file) => sum + skillFileSize(file), 0);
export function skillFilesIssue(files: readonly SkillFile[]) {
  if (files.length > skillLimits.files) return "skillFileCount";
  if (files.some(({ path }) => !relativePath(path, skillLimits.path)))
    return "skillFilePath";
  if (new Set(files.map(({ path }) => path)).size !== files.length)
    return "skillDuplicatePath";
  if (files.some((file) => skillFileSize(file) > skillLimits.file))
    return "skillFileSize";
  if (skillPackageSize(files) > skillLimits.total) return "skillTotal";
  if (!files.some((file) => file.path === "SKILL.md" && file.kind === "text"))
    return "skillRoot";
  return undefined;
}

function base64(bytes: Uint8Array) {
  const chunks: string[] = [];
  for (let index = 0; index < bytes.length; index += 8192) {
    chunks.push(String.fromCharCode(...bytes.subarray(index, index + 8192)));
  }
  return btoa(chunks.join(""));
}

export function packSkillFiles(
  files: readonly SkillFile[],
): Schema<"SkillFileInput">[] {
  return files.map((file) => {
    if (file.kind === "binary")
      return {
        path: file.path,
        encoding: "base64",
        content: base64(file.bytes),
      };
    const bytes = new TextEncoder().encode(file.text);
    // Match Core's envelope strategy for exceptional text with very high JSON
    // escape overhead; it is still decoded and edited as UTF-8 on the way back.
    return utf8Size(JSON.stringify(file.text)) - 2 > bytes.length * 3
      ? { path: file.path, encoding: "base64", content: base64(bytes) }
      : { path: file.path, encoding: "utf8", content: file.text };
  });
}

export type RevisionDraft<T> = {
  value: T;
  revision?: number;
  conflict?: "save" | "delete";
};
export const markDraftConflict = <T>(
  draft: RevisionDraft<T>,
  conflict: "save" | "delete",
): RevisionDraft<T> => ({ ...draft, conflict });
