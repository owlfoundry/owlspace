import type { Schema } from "./api/session";

export type Org = Schema<"SessionOrganization">;
export type Workspace = Schema<"SessionWorkspace">;
export type Tenancy = Schema<"TenancyMode">;
export const sections = [
  "overview",
  "members",
  "fleet",
  "settings",
  "account",
  "credentials",
] as const;
export type Section = (typeof sections)[number];

const uuid = /^[0-9a-f]{8}-(?:[0-9a-f]{4}-){3}[0-9a-f]{12}$/;
const invite = /^\/invite\/[0-9a-f]{64}$/;
export function safeReturn(path: unknown): string | null {
  if (typeof path !== "string" || !path.startsWith("/")) return null;
  if (path === "/account" || path === "/account/credentials") return path;
  const parts = path.slice(1).split("/");
  const section =
    parts.length > 1 && sections.some((entry) => entry === parts.at(-1));
  const ids = section ? parts.slice(0, -1) : parts;
  return ids.length <= 2 && ids.every((id) => uuid.test(id)) ? path : null;
}
export const isInvitation = (path: string) => invite.test(path);

const returnKey = "owlspace.return";
export function rememberReturn(path: string | null) {
  try {
    if (path && !isInvitation(path)) sessionStorage.setItem(returnKey, path);
    else sessionStorage.removeItem(returnKey);
  } catch {
    /* The default landing works when storage is disabled. */
  }
}
export function rememberedReturn() {
  try {
    const path = safeReturn(sessionStorage.getItem(returnKey));
    return path && !isInvitation(path) ? path : null;
  } catch {
    return null;
  }
}

export function workspacePath(
  tenancy: Tenancy,
  org: Org,
  workspace: Workspace,
  section?: Section,
) {
  const prefix =
    tenancy === "multi_organization" ? `/${org.organization_id}` : "";
  return `${prefix}/${workspace.workspace_id}${section && section !== "overview" ? `/${section}` : ""}`;
}

export function defaultWorkspace(organizations: Org[]) {
  for (const org of organizations) {
    const workspace = org.workspaces.find(
      (ws) => ws.is_default && ws.lifecycle === "active",
    );
    if (workspace) return { org, workspace };
  }
  return null;
}

export function resolveWorkspace(
  path: string,
  tenancy: Tenancy,
  organizations: Org[],
) {
  const ids = path.slice(1).split("/");
  const multi = tenancy === "multi_organization";
  if (ids.length > (multi ? 3 : 2)) return null;
  const section = ids[multi ? 2 : 1] ?? "overview";
  if (!(sections as readonly string[]).includes(section)) return null;
  for (const org of organizations) {
    if (multi && org.organization_id !== ids[0]) continue;
    const workspace = org.workspaces.find(
      (ws) => ws.workspace_id === ids[multi ? 1 : 0],
    );
    if (workspace) return { org, workspace, section: section as Section };
  }
  return null;
}
