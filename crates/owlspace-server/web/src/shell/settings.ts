import type { ComponentProps } from "react";
import type { PageWidth } from "../components/layout/PageLayout";
import type { Icon } from "../components/ui";
import type { Key } from "../i18n/provider";
import type { Org, Workspace } from "../routes";

export const settingScopes = ["personal", "workspace", "organization"] as const;
export type SettingScope = (typeof settingScopes)[number];
export const scopeLabels = {
  personal: "settings.personal",
  workspace: "settings.workspace",
  organization: "settings.organization",
} as const satisfies Record<SettingScope, Key>;

const admin = ({ workspace }: SettingAuthority) =>
  workspace?.effective_role === "admin";
const orgAdmin = ({ org }: SettingAuthority) =>
  org?.role === "owner" || org?.role === "admin";
const member = ({ workspace }: SettingAuthority) =>
  !!workspace && workspace.effective_role !== "viewer";
export const runtimeReader = (authority: SettingAuthority) =>
  member(authority) || orgAdmin(authority);
const hasOrg = ({ org }: SettingAuthority) => !!org;
const always = () => true;

type SettingAuthority = {
  org?: Org | undefined;
  workspace?: Workspace | undefined;
};
type Item = readonly [
  page: string,
  label: Key,
  icon: ComponentProps<typeof Icon>["name"],
  allow: (_authority: SettingAuthority) => boolean,
];

export const settingsRegistry = {
  personal: [
    ["profile", "settings.account", "mention", always],
    ["credentials", "settings.credentials", "lock", always],
    ["for-agents", "nav.forAgents", "sliders", hasOrg],
    ["connectors", "settings.connectors", "link", hasOrg],
  ],
  workspace: [
    ["general", "settings.general", "settings", admin],
    ["members", "settings.members", "people", admin],
    ["agent-context", "settings.agentContext", "sliders", runtimeReader],
    ["automation", "settings.automation", "clock", member],
    ["connectors", "settings.connectors", "link", always],
    ["projects", "settings.projects", "folder", always],
    ["dispatch-groups", "settings.dispatchGroups", "lock", admin],
    ["webhooks", "settings.webhooks", "globe", admin],
    ["limits", "settings.limits", "gauge", admin],
  ],
  organization: [
    ["general", "settings.general", "settings", orgAdmin],
    ["members", "settings.members", "people", orgAdmin],
    [
      "machines",
      "settings.machines",
      "monitor",
      ({ org }) => !!org && org.role !== "viewer",
    ],
    ["agent-context", "settings.agentContext", "sliders", orgAdmin],
    ["connectors", "settings.connectors", "link", always],
    ["webhooks", "settings.webhooks", "globe", orgAdmin],
    ["limits", "settings.orgLimits", "gauge", orgAdmin],
  ],
} as const satisfies Record<SettingScope, readonly Item[]>;

export type SettingPage<S extends SettingScope = SettingScope> =
  (typeof settingsRegistry)[S][number][0];

export const advancedWorkspacePages: ReadonlySet<string> = new Set([
  "dispatch-groups",
  "webhooks",
  "limits",
]);

export function settingsPageWidth(
  scope: SettingScope,
  page: string,
): PageWidth {
  if (scope === "personal" && page === "profile") return "narrow";
  if (
    scope === "workspace" &&
    (page === "general" || page === "webhooks" || page === "limits")
  )
    return "narrow";
  if (scope === "organization" && (page === "general" || page === "webhooks"))
    return "narrow";
  return "standard";
}
export function isSettingPage<S extends SettingScope>(
  scope: S,
  page: string,
): page is SettingPage<S> {
  return settingsRegistry[scope].some(([name]) => page === name);
}
export function visibleSettings<S extends SettingScope>(
  scope: S,
  authority: SettingAuthority,
) {
  return settingsRegistry[scope].filter(([, , , allows]) => allows(authority));
}
