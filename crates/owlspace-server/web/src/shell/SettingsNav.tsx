import { Icon } from "../components/ui";
import type { ComponentProps } from "react";
import { NavLink } from "react-router";
import { workspaceCapabilities } from "../api/capabilities";
import { useLocale } from "../i18n/provider";
import type { WorkspaceProps } from "../pages/Workspace";
import { settingsPath, workspacePath } from "../routes";
import { visibleSettings, type SettingPage } from "./settings";

const icons: Record<SettingPage, ComponentProps<typeof Icon>["name"]> = {
  account: "mention",
  credentials: "lock",
  agents: "search",
  machines: "monitor",
  connectors: "link",
  general: "settings",
  "agent-context": "sliders",
  "org-agent-context": "sliders",
  members: "mail",
  automation: "check",
  webhooks: "globe",
  limits: "file",
  organization: "folder",
};

export function SettingsNav({
  org,
  workspace,
  tenancy,
  page,
  close,
}: WorkspaceProps & {
  page: string | undefined;
  close: () => void;
}) {
  const { t } = useLocale();
  const links = visibleSettings(workspaceCapabilities(org, workspace));
  return (
    <div className="settings-nav-stack">
      <NavLink
        className="nav-link settings-back"
        aria-label={t("settings.back")}
        to={workspacePath(tenancy, org, workspace, "boards")}
        onClick={close}
      >
        <span aria-hidden="true">←</span>{" "}
        <span className="settings-link-text">{t("settings.back")}</span>
      </NavLink>
      <nav aria-label={t("settings")} className="settings-nav">
        {(
          ["personal", "settings.runtime", "workspace", "organization"] as const
        ).map((group) => {
          const items = links.filter((link) => link.group === group);
          return items.length ? (
            <section key={group} className="nav-group">
              <h2 className="nav-label">{t(group)}</h2>
              {items.map((item) => (
                <NavLink
                  key={item.page}
                  end
                  className="nav-link"
                  aria-label={t(item.key)}
                  title={t(item.key)}
                  data-current-section={page === item.page || undefined}
                  to={settingsPath(tenancy, org, workspace, item.page)}
                  onClick={close}
                >
                  <Icon name={icons[item.page]} />
                  <span className="settings-link-text">{t(item.key)}</span>
                </NavLink>
              ))}
            </section>
          ) : null;
        })}
      </nav>
    </div>
  );
}
