import type { OrgAuthority, WorkspaceAuthority } from "./capabilities.ts";
import type { Schema } from "./session";
import { workspaceKey } from "./workspace-cache.ts";

export type SpaceFileScope = Schema<"SpaceFileScope">;
export const quotaUnits = ["B", "KiB", "MiB", "GiB"] as const;
export type QuotaUnit = (typeof quotaUnits)[number];

export type SpaceDriveTarget =
  | { scope: "workspace"; org: string; workspace: string }
  | { scope: "organization" | "personal"; org: string };

export type SpaceDriveAccess = {
  visible: boolean;
  canWrite: boolean;
  canDelete: boolean;
};

export function spaceDriveCapabilities(
  org: OrgAuthority,
  workspace: WorkspaceAuthority,
): Record<SpaceFileScope, SpaceDriveAccess> {
  const organizationAdmin = org.role === "owner" || org.role === "admin";
  const organizationMember = org.role !== "viewer";
  const workspaceActive = workspace.lifecycle === "active";
  const workspaceMember = workspace.effective_role !== "viewer";
  return {
    workspace: {
      visible: true,
      canWrite: !org.suspended && workspaceActive && workspaceMember,
      canDelete: workspaceActive && workspaceMember,
    },
    organization: {
      visible: true,
      canWrite: organizationAdmin && !org.suspended,
      canDelete: organizationAdmin,
    },
    personal: {
      visible: organizationMember,
      canWrite: organizationMember && !org.suspended,
      canDelete: organizationMember,
    },
  };
}

export function visibleSpaceScopes(
  org: Pick<OrgAuthority, "role">,
): readonly SpaceFileScope[] {
  return org.role === "viewer"
    ? (["workspace", "organization"] as const)
    : (["workspace", "organization", "personal"] as const);
}

export function resolveSpaceScope(
  requested: string | null | undefined,
  org: Pick<OrgAuthority, "role">,
): SpaceFileScope {
  if (requested === "organization") return "organization";
  if (requested === "personal" && org.role !== "viewer") return "personal";
  return "workspace";
}

export function spaceDriveTarget(
  org: string,
  workspace: string,
  scope: SpaceFileScope,
): SpaceDriveTarget {
  return scope === "workspace" ? { scope, org, workspace } : { scope, org };
}

export function spaceDriveQueryKey(
  drive: SpaceDriveTarget,
  ...rest: readonly (string | number | boolean | null)[]
): readonly unknown[] {
  return drive.scope === "workspace"
    ? workspaceKey(
        { org: drive.org, workspace: drive.workspace },
        "files",
        "space",
        ...rest,
      )
    : (["space-files", drive.org, drive.scope, ...rest] as const);
}

export function spaceDriveAuthorityScope(drive: SpaceDriveTarget) {
  return drive.scope === "workspace"
    ? { org: drive.org, workspace: drive.workspace }
    : { org: drive.org };
}

export type PromoteWorkspace = Pick<
  Schema<"SessionWorkspace">,
  "workspace_id" | "name" | "effective_role" | "lifecycle"
>;

export type PromoteOrg = Pick<
  Schema<"SessionOrganization">,
  "organization_id" | "name" | "role" | "suspended"
> & {
  workspaces: readonly PromoteWorkspace[];
};

export function writablePromoteTargets(
  org: PromoteOrg,
  currentWorkspaceId?: string,
): {
  scopes: SpaceFileScope[];
  workspaces: PromoteWorkspace[];
  defaultWorkspaceId: string | undefined;
} {
  if (org.suspended) {
    return { scopes: [], workspaces: [], defaultWorkspaceId: undefined };
  }
  const workspaces = org.workspaces.filter(
    (entry) =>
      entry.lifecycle === "active" && entry.effective_role !== "viewer",
  );
  const scopes: SpaceFileScope[] = [];
  if (workspaces.length > 0) scopes.push("workspace");
  if (org.role === "owner" || org.role === "admin") scopes.push("organization");
  if (org.role !== "viewer") scopes.push("personal");
  const defaultWorkspaceId =
    workspaces.find((entry) => entry.workspace_id === currentWorkspaceId)
      ?.workspace_id ?? workspaces[0]?.workspace_id;
  return { scopes, workspaces, defaultWorkspaceId };
}

export function buildPromoteBody(input: {
  path: string;
  expected_revision: number;
  operation_id: string;
  target_scope: SpaceFileScope;
  target_workspace_id?: string | undefined;
}): Schema<"PromoteSpaceFile"> {
  return {
    path: input.path,
    expected_revision: input.expected_revision,
    operation_id: input.operation_id,
    target_scope: input.target_scope,
    target_workspace_id:
      input.target_scope === "workspace"
        ? (input.target_workspace_id ?? null)
        : null,
  };
}

export const quotaMultipliers: Record<QuotaUnit, number> = {
  B: 1,
  KiB: 1024,
  MiB: 1024 ** 2,
  GiB: 1024 ** 3,
};

const maxSafeBytes = BigInt(Number.MAX_SAFE_INTEGER);

export function isQuotaUnit(value: string): value is QuotaUnit {
  return value === "B" || value === "KiB" || value === "MiB" || value === "GiB";
}

export function quotaBytesToDraft(bytes: number | null | undefined): {
  amount: string;
  unit: QuotaUnit;
} {
  if (bytes == null) return { amount: "", unit: "MiB" };
  if (bytes === 0) return { amount: "0", unit: "MiB" };
  if (bytes % quotaMultipliers.GiB === 0)
    return { amount: String(bytes / quotaMultipliers.GiB), unit: "GiB" };
  if (bytes % quotaMultipliers.MiB === 0)
    return { amount: String(bytes / quotaMultipliers.MiB), unit: "MiB" };
  if (bytes % quotaMultipliers.KiB === 0)
    return { amount: String(bytes / quotaMultipliers.KiB), unit: "KiB" };
  return { amount: String(bytes), unit: "B" };
}

export function parseQuotaDraft(
  amount: string,
  unit: QuotaUnit,
): { ok: true; bytes: number | null } | { ok: false } {
  const trimmed = amount.trim();
  if (trimmed === "") return { ok: true, bytes: null };
  if (!/^\d+$/.test(trimmed)) return { ok: false };
  const total = BigInt(trimmed) * BigInt(quotaMultipliers[unit]);
  if (total > maxSafeBytes) return { ok: false };
  return { ok: true, bytes: Number(total) };
}

export function parseMemberQuotaDraft(
  amount: string,
  unit: QuotaUnit,
): { ok: true; bytes: number } | { ok: false } {
  const parsed = parseQuotaDraft(amount, unit);
  if (!parsed.ok || parsed.bytes === null) return { ok: false };
  return { ok: true, bytes: parsed.bytes };
}

export function memberDiffersFromOrgDefault(
  memberLimit: number | null | undefined,
  orgDefault: number | null | undefined,
): boolean {
  return (memberLimit ?? null) !== (orgDefault ?? null);
}
