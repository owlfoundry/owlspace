import type { BlockerFunction } from "react-router";
import type { ContextLayer, ContextTab } from "./api/agent-context-model";
import { isSettingPage, type SettingPage } from "./shell/settings.ts";
import type { Schema } from "./api/session";

export type Org = Schema<"SessionOrganization">;
export type Workspace = Schema<"SessionWorkspace">;
export type Tenancy = Schema<"TenancyMode">;
export const sections = [
  "boards",
  "cards",
  "inbox",
  "channels",
  "dms",
  "files",
  "for-agents",
  "settings",
] as const;
export type Section = (typeof sections)[number];

const uuid = /^[0-9a-f]{8}-(?:[0-9a-f]{4}-){3}[0-9a-f]{12}$/;
const invite = /^\/invite\/[0-9a-f]{64}$/;
function workspaceRoute(path: string, multi: boolean) {
  const parts = path.slice(1).split("/");
  const count = multi ? 2 : 1;
  if (
    parts.length < count ||
    !parts.slice(0, count).every((id) => uuid.test(id))
  )
    return null;
  const [section = "boards", ...tail] = parts.slice(count);
  if (!(sections as readonly string[]).includes(section)) return null;
  let reference: string | undefined;
  if (
    section === "settings" &&
    tail.length === 1 &&
    isSettingPage(tail[0] ?? "")
  )
    reference = tail[0];
  else if (
    ["boards", "channels", "dms"].includes(section) &&
    tail.length === 1 &&
    uuid.test(tail[0] ?? "")
  )
    reference = tail[0];
  else if (section === "cards" && tail.length === 1 && uuid.test(tail[0] ?? ""))
    reference = tail[0];
  else if (
    section === "cards" &&
    tail.length === 2 &&
    tail[0] === "by-number" &&
    /^[1-9]\d{0,18}$/.test(tail[1] ?? "")
  )
    reference = tail[1];
  else if (tail.length || section === "cards") return null;
  return {
    org: multi ? parts[0] : undefined,
    workspace: parts[count - 1],
    section: section as Section,
    reference,
  };
}

export function safeReturn(path: unknown): string | null {
  if (typeof path !== "string" || !path.startsWith("/")) return null;
  const pathname = path.split(/[?#]/, 1)[0] ?? "";
  if (
    pathname === "/account" ||
    pathname === "/account/credentials" ||
    pathname === "/inbox"
  )
    return path;
  return workspaceRoute(pathname, false) || workspaceRoute(pathname, true)
    ? path
    : null;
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
  return `${prefix}/${workspace.workspace_id}${section ? `/${section}` : ""}`;
}

export function settingsPath(
  tenancy: Tenancy,
  org: Org,
  workspace: Workspace,
  page: SettingPage = "account",
) {
  return `${workspacePath(tenancy, org, workspace, "settings")}/${page}`;
}

export function connectorsPath(
  tenancy: Tenancy,
  org: Org,
  workspace: Workspace,
  scope?: "personal" | "workspace" | "organization",
) {
  const path = settingsPath(tenancy, org, workspace, "connectors");
  return scope ? `${path}?${new URLSearchParams({ scope })}` : path;
}

export function blockAgentContextNavigation(
  { currentLocation, nextLocation }: Parameters<BlockerFunction>[0],
  navigationLocked: boolean,
  contextDirty: boolean,
) {
  const changedPath = currentLocation.pathname !== nextLocation.pathname;
  return navigationLocked
    ? changedPath || currentLocation.search !== nextLocation.search
    : contextDirty && changedPath;
}

export function agentContextPath(
  tenancy: Tenancy,
  org: Org,
  workspace: Workspace,
  layer: ContextLayer,
  tab: ContextTab,
) {
  const path =
    layer === "personal"
      ? workspacePath(tenancy, org, workspace, "for-agents")
      : settingsPath(
          tenancy,
          org,
          workspace,
          layer === "organization" ? "org-agent-context" : "agent-context",
        );
  return `${path}?${new URLSearchParams({ tab })}`;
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

export function inboxWorkspace(organizations: Org[], recent?: string | null) {
  for (const org of organizations) {
    const workspace = org.workspaces.find(
      (entry) => entry.workspace_id === recent && entry.lifecycle === "active",
    );
    if (workspace) return { org, workspace };
  }
  const preferred = defaultWorkspace(organizations);
  if (preferred) return preferred;
  for (const org of organizations) {
    const workspace = org.workspaces.find(
      (entry) => entry.lifecycle === "active",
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
  const route = workspaceRoute(path, tenancy === "multi_organization");
  if (!route) return null;
  for (const org of organizations) {
    if (route.org && org.organization_id !== route.org) continue;
    const workspace = org.workspaces.find(
      (entry) => entry.workspace_id === route.workspace,
    );
    if (workspace)
      return {
        org,
        workspace,
        section: route.section,
        reference: route.reference,
      };
  }
  return null;
}
