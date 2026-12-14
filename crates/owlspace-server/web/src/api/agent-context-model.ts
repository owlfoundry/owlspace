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
export const instructionItemRoutes = {
  organization: `${instructionRoutes.organization}/{item}`,
  workspace: `${instructionRoutes.workspace}/{item}`,
  personal: `${instructionRoutes.personal}/{item}`,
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

export type InstructionItem = Schema<"InstructionItem">;
export type InstructionFields = Pick<
  InstructionItem,
  "title" | "body" | "enabled"
>;
type InstructionQuota = Pick<
  Schema<"InstructionItemList">,
  "total_chars" | "max_items" | "max_item_chars" | "max_total_chars"
> & { items: readonly Pick<InstructionItem, "id" | "body">[] };
export const instructionTitleLimit = 120;
export const instructionLayerBytes = 16 * 1024;

// Match Rust str::trim (Unicode White_Space), rather than JS trim (which also strips BOM).
const hasInstructionText = (text: string) =>
  /[^\p{White_Space}]/u.test(text) && !text.includes("\0");

export function instructionIssue(
  value: InstructionFields,
  list: InstructionQuota,
  id?: string,
) {
  if (
    !hasInstructionText(value.title) ||
    scalarCount(value.title) > instructionTitleLimit
  )
    return "title";
  const chars = scalarCount(value.body);
  if (!hasInstructionText(value.body) || chars > list.max_item_chars)
    return "body";
  if (id === undefined && list.items.length >= list.max_items) return "count";
  const previous = list.items.find((item) => item.id === id);
  if (
    list.total_chars - (previous ? scalarCount(previous.body) : 0) + chars >
    list.max_total_chars
  )
    return "total";
  return undefined;
}

export type InstructionDraft = {
  fields: InstructionFields;
  base?: InstructionItem;
};
export type InstructionIntent =
  | { kind: "save" }
  | { kind: "toggle"; item: InstructionItem; enabled: boolean }
  | { kind: "move"; move: InstructionMove }
  | { kind: "delete"; item: InstructionItem };
export type InstructionEditorState = {
  draft: InstructionDraft | null;
  conflict: InstructionIntent | null;
};

export function cancelInstructionConflict(
  state: InstructionEditorState,
): InstructionEditorState {
  return state.conflict && state.conflict.kind !== "save"
    ? { ...state, conflict: null }
    : state;
}

export function instructionEditingLocked(
  conflict: InstructionEditorState["conflict"],
  pending: boolean,
) {
  return pending || (conflict !== null && conflict.kind !== "save");
}

export function selectedInstruction(
  items: readonly InstructionItem[],
  selection: string | null,
  state: InstructionEditorState,
) {
  const { conflict, draft } = state;
  if (conflict?.kind === "delete") {
    const target = conflict.item;
    return draft?.base?.id === target.id
      ? draft.base
      : (items.find(({ id }) => id === target.id) ?? target);
  }
  return (
    draft?.base ??
    (selection === null ? items[0] : items.find(({ id }) => id === selection))
  );
}

export function instructionWriteFailure(
  status: number,
  code: string | undefined,
) {
  if (status === 409 && code === "revision_conflict") return "revision";
  if (status === 422 && code === "instruction_full") return "quota";
  return undefined;
}

function escapeInstructionXml(text: string, attr: boolean) {
  return text.replace(
    // eslint-disable-next-line no-control-regex -- XML 1.0 forbids these controls.
    /[&<>"\n\r\t\u0000-\u0008\u000B\u000C\u000E-\u001F\uFFFE\uFFFF]/gu,
    (ch) => {
      switch (ch) {
        case "&":
          return "&amp;";
        case "<":
          return "&lt;";
        case ">":
          return "&gt;";
        case '"':
          return attr ? "&quot;" : ch;
        case "\n":
          return attr ? "&#10;" : ch;
        case "\r":
          return "&#13;";
        case "\t":
          return attr ? "&#9;" : ch;
        default:
          return "\uFFFD";
      }
    },
  );
}

// Each input layer is already in the API's stable position/created_at/id order.
export function renderInstructionXml(
  layers: readonly (readonly Pick<
    InstructionItem,
    "id" | "scope" | "title" | "body" | "enabled"
  >[])[],
  layerBudget = instructionLayerBytes,
) {
  let xml = "";
  let omitted = 0;
  for (const items of layers) {
    let used = 0;
    for (const item of items) {
      if (!item.enabled) continue;
      const block = `<instruction scope="${item.scope}" id="${item.id}" title="${escapeInstructionXml(item.title, true)}">\n${escapeInstructionXml(item.body, false)}\n</instruction>\n`;
      const bytes = utf8Size(block);
      if (used + bytes > layerBudget) omitted++;
      else {
        used += bytes;
        xml += block;
      }
    }
  }
  return { xml: xml ? `<instructions>\n${xml}</instructions>` : "", omitted };
}

const minPosition = -(2 ** 31);
const maxPosition = 2 ** 31 - 1;

export function nextInstructionPosition(
  items: readonly Pick<InstructionItem, "position">[],
) {
  return Math.min(maxPosition, (items.at(-1)?.position ?? 0) + 1024);
}

type Positioned = Pick<InstructionItem, "id" | "position" | "revision">;
export type InstructionMove = {
  id: string;
  neighbor: string;
  direction: -1 | 1;
};

export function instructionMovePlan(
  items: readonly Positioned[],
  move: InstructionMove,
) {
  const index = items.findIndex((item) => item.id === move.id);
  const neighbor = items.findIndex((item) => item.id === move.neighbor);
  if (index < 0 || neighbor < 0 || index === neighbor) return undefined;
  // A partially applied reorder may already be on the right side but not adjacent.
  if (index === neighbor + move.direction) return [];
  const ordered = [...items];
  const item = items[index]!;
  ordered.splice(index, 1);
  const near = neighbor - Number(index < neighbor) + Number(move.direction > 0);
  ordered.splice(near, 0, item);
  // First try just the moved row. Duplicate or adjacent positions may require
  // fitting a small contiguous segment between its unchanged outer neighbors.
  for (let length = 1; length <= ordered.length; length++) {
    for (
      let start = Math.max(0, near + 1 - length);
      start <= Math.min(near, ordered.length - length);
      start++
    ) {
      const end = start + length;
      const low = ordered[start - 1]?.position ?? minPosition - 1;
      const high = ordered[end]?.position ?? maxPosition + 1;
      if (high - low <= length) continue;
      if (length === 1 && low >= minPosition && high <= maxPosition) {
        return [{ ...item, position: Math.floor((low + high) / 2) }];
      }
      const step = Math.min(1024, Math.floor((high - low) / (length + 1)));
      const first = Math.max(
        low + 1,
        Math.min(
          high - (length - 1) * step - 1,
          (ordered[start]?.position ?? 0) - step,
        ),
      );
      const earlier: Positioned[] = [];
      const later: Positioned[] = [];
      let moved: Positioned | undefined;
      for (const [offset, row] of ordered.slice(start, end).entries()) {
        const position = first + offset * step;
        if (position === row.position) continue;
        const patch = { ...row, position };
        if (row.id === item.id) moved = patch;
        else if (position < row.position) earlier.push(patch);
        else later.unshift(patch);
      }
      // Open space before moving the target. On a partial commit, untouched
      // siblings keep their relative order even if the target drifts among them.
      return [...earlier, ...later, ...(moved ? [moved] : [])];
    }
  }
  return undefined;
}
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
