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
    page: "connections",
    group: "settings.runtime",
    key: "settings.connections",
    allow: (c: WorkspaceCapabilities) => c.organizationMember,
  },
  {
    page: "general",
    group: "workspace",
    key: "settings.general",
    allow: (c: WorkspaceCapabilities) => c.workspaceAdmin,
  },
  {
    page: "members",
    group: "workspace",
    key: "settings.members",
    allow: (c: WorkspaceCapabilities) => c.workspaceAdmin,
  },
  {
    page: "agents",
    group: "settings.runtime",
    key: "settings.agents",
    allow: (c: WorkspaceCapabilities) =>
      c.workspaceMember || c.organizationAdmin,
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
  if (section === "fleet") return { page: "agents", query: {} } as const;
  if (
    section === "settings" &&
    (reference === "my-machines" || reference === "cloud")
  ) {
    return {
      page: "connections",
      query: { type: reference === "cloud" ? "cloud" : "local" },
    } as const;
  }
  return null;
}
