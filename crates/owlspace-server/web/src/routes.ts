import type { BlockerFunction } from "react-router";
import type { ContextLayer, ContextTab } from "./api/agent-context-model";
import {
  isSettingPage,
  runtimeReader,
  visibleSettings,
  type SettingPage,
  type SettingScope,
} from "./shell/settings.ts";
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
  "agents",
  "for-agents",
  "settings",
] as const;
export type Section = (typeof sections)[number];

export const uuid = /^[0-9a-f]{8}-(?:[0-9a-f]{4}-){3}[0-9a-f]{12}$/;
const legacyWorkspacePages = new Set([
  "account",
  "credentials",
  "organization",
  "org-agent-context",
  "machines",
  "agents",
]);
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
    (isSettingPage("workspace", tail[0] ?? "") ||
      legacyWorkspacePages.has(tail[0] ?? ""))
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

export function surfaceOpenId(path: string): string | null {
  const id = path.startsWith("/open/") ? path.slice(6) : "";
  return id && !/[^a-z0-9-]/.test(id) ? id : null;
}

export function safeReturn(path: unknown): string | null {
  if (typeof path !== "string" || !path.startsWith("/") || path.includes("\\"))
    return null;
  if (
    [...path].some(
      (character) =>
        character.charCodeAt(0) < 32 || character.charCodeAt(0) === 127,
    )
  )
    return null;
  const pathname = path.split(/[?#]/, 1)[0] ?? "";
  if (pathname.startsWith("/open/")) return surfaceOpenId(path) ? path : null;
  if (pathname.includes("//")) return null;
  if (
    pathname === "/inbox" ||
    personalRoute(pathname, false) ||
    personalRoute(pathname, true) ||
    organizationRoute(pathname, false) !== null ||
    organizationRoute(pathname, true) !== null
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
  org: Pick<Org, "organization_id">,
  workspace: Pick<Workspace, "workspace_id">,
  section?: Section,
) {
  const prefix =
    tenancy === "multi_organization" ? `/${org.organization_id}` : "";
  return `${prefix}/${workspace.workspace_id}${section ? `/${section}` : ""}`;
}

export function settingsPath(
  tenancy: Tenancy,
  org: Pick<Org, "organization_id">,
  workspace: Pick<Workspace, "workspace_id">,
  page?: SettingPage<"workspace">,
) {
  const base = workspacePath(tenancy, org, workspace, "settings");
  return page ? `${base}/${page}` : base;
}

export function personalSettingsPath(
  tenancy: Tenancy,
  org: Org | undefined,
  page: SettingPage<"personal"> = "profile",
) {
  if (page === "profile") return "/account";
  const prefix =
    tenancy === "multi_organization" && org
      ? `/account/${org.organization_id}`
      : "/account";
  return `${prefix}/${page}`;
}

export function organizationSettingsPath(
  tenancy: Tenancy,
  org: Pick<Org, "organization_id">,
  page?: SettingPage<"organization">,
) {
  const base =
    tenancy === "multi_organization"
      ? `/organization/${org.organization_id}/settings`
      : "/organization/settings";
  return page ? `${base}/${page}` : base;
}

export function connectorsPath(
  tenancy: Tenancy,
  org: Org,
  workspace: Workspace | undefined,
  scope: SettingScope = "workspace",
) {
  if (scope === "personal")
    return personalSettingsPath(tenancy, org, "connectors");
  if (scope === "organization")
    return organizationSettingsPath(tenancy, org, "connectors");
  return workspace
    ? settingsPath(tenancy, org, workspace, "connectors")
    : undefined;
}

function personalRoute(path: string, multi: boolean) {
  if (path === "/account") return { page: "profile" as const };
  if (path === "/account/credentials") return { page: "credentials" as const };
  const [root, orgOrPage, scopedPage, ...tail] = path.slice(1).split("/");
  if (
    root !== "account" ||
    tail.length ||
    (multi ? !uuid.test(orgOrPage ?? "") : scopedPage !== undefined)
  )
    return null;
  const page = multi ? scopedPage : orgOrPage;
  if (!page || page === "profile" || !isSettingPage("personal", page))
    return null;
  return { page, org: multi ? orgOrPage : undefined };
}

function organizationRoute(path: string, multi: boolean) {
  const [root, orgOrSettings, settingsOrPage, scopedPage, ...tail] = path
    .slice(1)
    .split("/");
  if (
    root !== "organization" ||
    tail.length ||
    (multi
      ? !uuid.test(orgOrSettings ?? "") || settingsOrPage !== "settings"
      : orgOrSettings !== "settings" || scopedPage !== undefined)
  )
    return null;
  const page = multi ? scopedPage : settingsOrPage;
  let canonicalPage: SettingPage<"organization"> | undefined;
  if (page === "workspaces") canonicalPage = "general";
  else if (page !== undefined) {
    if (!isSettingPage("organization", page)) return null;
    canonicalPage = page;
  }
  return {
    org: multi ? orgOrSettings : undefined,
    page: canonicalPage,
    requested: page,
  };
}

export type SettingsTarget =
  | { scope: "personal"; page: SettingPage<"personal">; org?: Org | undefined }
  | { scope: "organization"; page: SettingPage<"organization">; org: Org }
  | {
      scope: "workspace";
      page: SettingPage<"workspace">;
      org: Org;
      workspace: Workspace;
    };

export function settingsTargetPath(tenancy: Tenancy, target: SettingsTarget) {
  if (target.scope === "personal")
    return personalSettingsPath(tenancy, target.org, target.page);
  if (target.scope === "organization")
    return organizationSettingsPath(tenancy, target.org, target.page);
  return settingsPath(tenancy, target.org, target.workspace, target.page);
}

export function firstSettings<S extends SettingScope>(
  scope: S,
  org?: Org,
  workspace?: Workspace,
): SettingPage<S> | undefined {
  return visibleSettings(scope, { org, workspace })[0]?.[0] as
    SettingPage<S> | undefined;
}

function queryString(params: URLSearchParams) {
  return params.size ? `?${params}` : "";
}

export function agentsQuery(
  search: string,
  { switching = false, includeAdd = true } = {},
) {
  if (switching) return "";
  const source = new URLSearchParams(search);
  const clean = new URLSearchParams();
  const machine = source.get("machine") ?? source.get("connection");
  if (machine && uuid.test(machine)) clean.set("machine", machine);
  const agent = source.get("agent");
  if (agent && uuid.test(agent)) clean.set("agent", agent);
  if (includeAdd && source.get("add") === "1") clean.set("add", "1");
  return queryString(clean);
}

export function agentsRedirect(
  location: { pathname: string; search: string; hash: string },
  tenancy: Tenancy,
  scope: NonNullable<ReturnType<typeof resolveWorkspace>>,
) {
  const { org, workspace, section, reference } = scope;
  const legacy =
    section === "settings" &&
    reference === "agents" &&
    new URLSearchParams(location.search).get("tab") !== "groups";
  if (!legacy && section !== "agents") return null;
  if (!runtimeReader(scope))
    return workspacePath(tenancy, org, workspace, "boards");
  const path = workspacePath(tenancy, org, workspace, "agents");
  const query = agentsQuery(location.search);
  return path !== location.pathname || query !== location.search
    ? path + query + location.hash
    : null;
}

export function settingsQuery(
  search: string,
  page: SettingPage,
  switching = false,
) {
  const source = new URLSearchParams(search);
  const clean = new URLSearchParams();
  const tab = source.get("tab");
  if (
    (page === "agent-context" || page === "for-agents") &&
    (tab === "instructions" || tab === "memory" || tab === "skills")
  )
    clean.set("tab", tab);
  if (page === "members" && (tab === "members" || tab === "invites"))
    clean.set("tab", tab);
  if (page === "automation") {
    if (tab === "schedules" || tab === "triggers") clean.set("tab", tab);
    if (source.get("show") === "triggers") clean.set("show", "triggers");
  }
  if (!switching && page === "projects") {
    for (const key of ["project", "machine"]) {
      const id = source.get(key);
      if (id && uuid.test(id)) clean.set(key, id);
    }
  }
  if (!switching && (page === "machines" || page === "dispatch-groups")) {
    const machineId = source.get("machine");
    const machine =
      machineId && uuid.test(machineId)
        ? machineId
        : page === "machines"
          ? source.get("connection")
          : null;
    if (machine && uuid.test(machine)) clean.set("machine", machine);
    if (page === "machines") {
      const workspace = source.get("workspace");
      const setup = source.get("setup");
      if (workspace && uuid.test(workspace)) clean.set("workspace", workspace);
      if (setup === "local" || setup === "cloud") clean.set("setup", setup);
      if (source.get("return") === "agents") clean.set("return", "agents");
    }
  }
  return queryString(clean);
}

function defaultSettingsOrganization(
  organizations: Org[],
  recent?: string | null,
  selectedOrg?: Org,
) {
  return (
    selectedOrg ??
    inboxWorkspace(organizations, recent)?.org ??
    organizations[0]
  );
}

export function resolveSettings(
  pathname: string,
  search: string,
  tenancy: Tenancy,
  organizations: Org[],
  recent?: string | null,
  selectedOrg?: Org,
): {
  target: SettingsTarget;
  redirect: string | null;
  legacyMachineWorkspace?: Workspace;
} | null {
  const multi = tenancy === "multi_organization";
  const personal = personalRoute(pathname, multi);
  const organization = organizationRoute(pathname, multi);
  const work = resolveWorkspace(pathname, tenancy, organizations);
  const currentOrg = defaultSettingsOrganization(
    organizations,
    recent,
    selectedOrg,
  );
  let target: SettingsTarget;
  let requested: string | undefined;
  const original = pathname + search;
  let legacyMachineWorkspace: Workspace | undefined;
  if (personal) {
    const org = personal.org
      ? organizations.find((entry) => entry.organization_id === personal.org)
      : currentOrg;
    if (personal.org && !org) return null;
    target = { scope: "personal", page: personal.page, org };
    requested = personal.page;
  } else if (organization) {
    const org = organization.org
      ? organizations.find(
          (entry) => entry.organization_id === organization.org,
        )
      : organizations[0];
    if (!org) return null;
    requested = organization.requested;
    target = {
      scope: "organization",
      page: organization.page ?? "general",
      org,
    };
  } else if (
    work &&
    (work.section === "settings" || work.section === "for-agents")
  ) {
    const { org, workspace } = work;
    const params = new URLSearchParams(search);
    const page = work.section === "for-agents" ? "for-agents" : work.reference;
    requested = page;
    if (page === "agents" && params.get("tab") !== "groups") return null;
    if (
      page === "account" ||
      page === "credentials" ||
      page === "for-agents" ||
      (page === "connectors" && params.get("scope") === "personal")
    ) {
      target = {
        scope: "personal",
        org,
        page: page === "account" ? "profile" : page,
      };
    } else if (
      page === "organization" ||
      page === "org-agent-context" ||
      page === "machines" ||
      ((page === "connectors" || page === "webhooks") &&
        params.get("scope") === "organization")
    ) {
      target = {
        scope: "organization",
        org,
        page:
          page === "organization"
            ? "general"
            : page === "org-agent-context"
              ? "agent-context"
              : page,
      };
      if (page === "machines") {
        legacyMachineWorkspace = workspace;
        params.set("workspace", workspace.workspace_id);
        search = queryString(params);
      }
    } else {
      const selected =
        page === "agents" && params.get("tab") === "groups"
          ? "dispatch-groups"
          : page;
      target = {
        scope: "workspace",
        org,
        workspace,
        page:
          selected && isSettingPage("workspace", selected)
            ? selected
            : "general",
      };
    }
  } else return null;
  const items = visibleSettings(target.scope, {
    org: target.org,
    workspace: target.scope === "workspace" ? target.workspace : undefined,
  });
  const allowed =
    items.some(([name]) => name === target.page) && requested !== undefined;
  if (!allowed) {
    const first = items[0]?.[0];
    if (!first) return null;
    target = { ...target, page: first } as SettingsTarget;
  }
  const path = settingsTargetPath(tenancy, target);
  const query =
    target.page === "profile" && pathname === path
      ? search
      : allowed
        ? settingsQuery(search, target.page)
        : "";
  const canonical = path + query;
  return {
    target,
    redirect: canonical === original ? null : canonical,
    ...(legacyMachineWorkspace ? { legacyMachineWorkspace } : {}),
  };
}

export const recentWorkspaceKey = (account: string) =>
  `owlspace.inbox-workspace.${account}`;
export function readRecentWorkspace(account: string) {
  try {
    return sessionStorage.getItem(recentWorkspaceKey(account));
  } catch {
    return null;
  }
}

/** Resolve a work entry before consulting recent workspaces; router state belongs to one account. */
export function settingsEntry(
  tenancy: Tenancy,
  organizations: Org[],
  account: string,
  state: unknown,
) {
  if (
    !state ||
    typeof state !== "object" ||
    !("account" in state) ||
    state.account !== account
  )
    return {};
  const org =
    "organizationId" in state
      ? organizations.find(
          ({ organization_id }) => organization_id === state.organizationId,
        )
      : undefined;
  const path = "returnTo" in state ? safeReturn(state.returnTo) : null;
  if (!path) return { org };
  const route = resolveWorkspace(
    path.split(/[?#]/, 1)[0] ?? "",
    tenancy,
    org ? [org] : organizations,
  );
  const returnTo =
    route && workspaceReturn(path, tenancy, route.org, route.workspace);
  return route && returnTo
    ? { org: route.org, entry: { workspace: route.workspace, returnTo } }
    : { org };
}

export function settingsWorkspace(
  target: SettingsTarget,
  tenancy: Tenancy,
  recent: string | null,
  account: string,
  state: unknown,
) {
  const { org } = target;
  if (!org) return {};
  const { entry } = settingsEntry(tenancy, [org], account, state);
  const workspace =
    target.scope === "workspace"
      ? target.workspace
      : (entry?.workspace ??
        inboxWorkspace([org], recent)?.workspace ??
        org.workspaces.find(({ lifecycle }) => lifecycle === "archived"));
  const returnTo =
    entry && entry.workspace.workspace_id === workspace?.workspace_id
      ? entry.returnTo
      : undefined;
  return {
    workspace,
    returnTo,
    state: { account, organizationId: org.organization_id, returnTo },
  };
}

export function workspaceReturn(
  path: unknown,
  tenancy: Tenancy,
  org: Org,
  workspace: Workspace,
) {
  const safe = safeReturn(path);
  if (!safe || workspace.lifecycle !== "active") return null;
  const { pathname, search, hash } = new URL(safe, "https://local.invalid");
  const work = resolveWorkspace(pathname, tenancy, [org]);
  if (
    !work ||
    work.workspace.workspace_id !== workspace.workspace_id ||
    work.section === "settings" ||
    work.section === "for-agents"
  )
    return null;
  if (work.section !== "agents") return safe;
  if (!runtimeReader(work)) return null;
  return (
    workspacePath(tenancy, org, workspace, "agents") +
    agentsQuery(search, { includeAdd: false }) +
    hash
  );
}

export type BlockOrgScope = {
  tenancy: Tenancy;
  organizations: Org[];
  account: string;
  recent?: string | null | undefined;
};

function resolvedStateOrgId(
  pathname: string,
  state: unknown,
  orgScope: BlockOrgScope,
): string | undefined {
  const personal = personalRoute(
    pathname,
    orgScope.tenancy === "multi_organization",
  );
  if (!personal || personal.org) return undefined;
  return defaultSettingsOrganization(
    orgScope.organizations,
    orgScope.recent,
    settingsEntry(
      orgScope.tenancy,
      orgScope.organizations,
      orgScope.account,
      state,
    ).org,
  )?.organization_id;
}

export function blockAgentContextNavigation(
  { currentLocation, nextLocation }: Parameters<BlockerFunction>[0],
  navigationLocked: boolean,
  contextDirty: boolean,
  draftQueryKeys: readonly (string | undefined)[] = [],
  orgScope?: BlockOrgScope,
) {
  const changedPath = currentLocation.pathname !== nextLocation.pathname;
  const changedStateOrg =
    !changedPath &&
    orgScope !== undefined &&
    resolvedStateOrgId(
      currentLocation.pathname,
      currentLocation.state,
      orgScope,
    ) !==
      resolvedStateOrgId(nextLocation.pathname, nextLocation.state, orgScope);
  return navigationLocked
    ? changedPath ||
        currentLocation.search !== nextLocation.search ||
        changedStateOrg
    : (contextDirty || draftQueryKeys.length > 0) &&
        (changedPath ||
          changedStateOrg ||
          draftQueryKeys.some(
            (key) =>
              key !== undefined &&
              new URLSearchParams(currentLocation.search).get(key) !==
                new URLSearchParams(nextLocation.search).get(key),
          ));
}

export function agentContextPath(
  tenancy: Tenancy,
  org: Org,
  workspace: Workspace | undefined,
  layer: ContextLayer,
  tab: ContextTab,
) {
  const path =
    layer === "personal"
      ? personalSettingsPath(tenancy, org, "for-agents")
      : layer === "organization"
        ? organizationSettingsPath(tenancy, org, "agent-context")
        : workspace
          ? settingsPath(tenancy, org, workspace, "agent-context")
          : undefined;
  return path ? `${path}?${new URLSearchParams({ tab })}` : undefined;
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
      (entry) =>
        entry.workspace_id === route.workspace && entry.lifecycle !== "deleted",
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
