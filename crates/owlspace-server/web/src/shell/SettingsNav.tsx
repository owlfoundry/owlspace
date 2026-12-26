import type { ReactNode } from "react";
import { Icon } from "../components/ui";
import { NavLink, useLocation } from "react-router";
import { useLocale } from "../i18n/provider";
import {
  organizationSettingsPath,
  personalSettingsPath,
  settingsPath,
  settingsTargetPath,
  type Org,
  type SettingsTarget,
  type Tenancy,
  type Workspace,
} from "../routes";
import { scopeLabels, visibleSettings } from "./settings";

export function useSettingsEntry(account: string) {
  const where = useLocation();
  return { returnTo: `${where.pathname}${where.search}${where.hash}`, account };
}

export function settingsDestinations(
  tenancy: Tenancy,
  org?: Org,
  workspace?: Workspace,
) {
  return {
    personal: personalSettingsPath(tenancy, org),
    workspace:
      org && workspace ? settingsPath(tenancy, org, workspace) : undefined,
    organization: org ? organizationSettingsPath(tenancy, org) : undefined,
  };
}

export function SettingsCrossLinks({
  tenancy,
  org,
  workspace,
  exclude,
  state,
  close,
}: {
  tenancy: Tenancy;
  org?: Org | undefined;
  workspace?: Workspace | undefined;
  exclude?: SettingsTarget["scope"];
  state: unknown;
  close: () => void;
}) {
  const { t } = useLocale();
  const destinations = settingsDestinations(tenancy, org, workspace);
  return (["workspace", "organization"] as const).map((scope) => {
    const to = destinations[scope];
    return to && scope !== exclude ? (
      <NavLink
        key={scope}
        to={to}
        state={state}
        onClick={close}
        className="nav-link"
      >
        <Icon name={scope === "organization" ? "building" : "settings"} />
        <span>{t(scopeLabels[scope])}</span>
      </NavLink>
    ) : null;
  });
}

export function SettingsNav({
  target,
  tenancy,
  state,
  close,
  children,
}: {
  target: SettingsTarget;
  tenancy: Tenancy;
  state: unknown;
  close: () => void;
  children?: ReactNode;
}) {
  const { t } = useLocale();
  return (
    <nav aria-label={t(scopeLabels[target.scope])} className="settings-nav">
      {visibleSettings(target.scope, {
        org: target.org,
        workspace: target.scope === "workspace" ? target.workspace : undefined,
      }).map(([page, label, icon]) => (
        <NavLink
          key={page}
          end
          to={settingsTargetPath(tenancy, {
            ...target,
            page,
          } as SettingsTarget)}
          state={state}
          onClick={close}
          className="nav-link"
          data-current-section={target.page === page || undefined}
        >
          <Icon name={icon} />
          <span>{t(label)}</span>
        </NavLink>
      ))}
      {children}
    </nav>
  );
}
