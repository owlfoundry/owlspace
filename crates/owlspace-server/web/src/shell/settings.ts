import type { WorkspaceCapabilities } from "../api/capabilities";
import type { Key } from "../i18n/provider";

export const settingItems = [
  {
    page: "account",
    group: "personal",
    key: "settings.account",
    allow: () => true,
  },
  {
    page: "credentials",
    group: "personal",
    key: "settings.credentials",
    allow: () => true,
  },
  {
    page: "agents",
    group: "settings.runtime",
    key: "settings.agents",
    allow: (c: WorkspaceCapabilities) =>
      c.workspaceMember || c.organizationAdmin,
  },
  {
    page: "machines",
    group: "settings.runtime",
    key: "settings.machines",
    allow: (c: WorkspaceCapabilities) =>
      c.workspaceMember || c.organizationAdmin,
  },
  {
    page: "connectors",
    group: "settings.runtime",
    key: "settings.connectors",
    allow: () => true,
  },
  {
    page: "general",
    group: "workspace",
    key: "settings.general",
    allow: (c: WorkspaceCapabilities) => c.workspaceAdmin,
  },
  {
    page: "agent-context",
    group: "workspace",
    key: "settings.agentContext",
    allow: (c: WorkspaceCapabilities) =>
      c.workspaceMember || c.organizationAdmin,
  },
  {
    page: "members",
    group: "workspace",
    key: "settings.members",
    allow: (c: WorkspaceCapabilities) => c.workspaceAdmin,
  },
  {
    page: "automation",
    group: "workspace",
    key: "settings.automation",
    allow: (c: WorkspaceCapabilities) => c.workspaceMember,
  },
  {
    page: "webhooks",
    group: "workspace",
    key: "settings.webhooks",
    allow: (c: WorkspaceCapabilities) => c.webhooks,
  },
  {
    page: "limits",
    group: "workspace",
    key: "settings.limits",
    allow: (c: WorkspaceCapabilities) => c.workspaceAdmin,
  },
  {
    page: "organization",
    group: "organization",
    key: "settings.organization",
    allow: (c: WorkspaceCapabilities) => c.organizationAdmin,
  },
  {
    page: "org-agent-context",
    group: "organization",
    key: "settings.agentContext",
    allow: (c: WorkspaceCapabilities) => c.organizationAdmin,
  },
] as const satisfies readonly {
  page: string;
  group: Key;
  key: Key;
  allow: (_c: WorkspaceCapabilities) => boolean;
}[];

export const visibleSettings = (capabilities: WorkspaceCapabilities) =>
  settingItems.filter((item) => item.allow(capabilities));
export type SettingPage = (typeof settingItems)[number]["page"];
export const isSettingPage = (value: string): value is SettingPage =>
  settingItems.some(({ page }) => page === value);

export function legacyRuntimeRoute(section: string, reference?: string) {
  if (section === "fleet") return "agents";
  if (
    section === "settings" &&
    (reference === "connections" ||
      reference === "cloud" ||
      reference === "my-machines")
  )
    return "machines";
  return null;
}

export function legacyRuntimeSearch(
  section: string,
  reference: string | undefined,
  search: string,
) {
  const params = new URLSearchParams(search);
  if (section === "settings" && params.get("setup") === "1") {
    params.set(
      "setup",
      reference === "my-machines" || params.get("type") === "local"
        ? "local"
        : "cloud",
    );
  }
  if (section === "settings") params.delete("type");
  return params.toString();
}
