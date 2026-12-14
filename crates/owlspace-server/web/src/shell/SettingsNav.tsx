import { NavLink } from "react-router";
import { workspaceCapabilities } from "../api/capabilities";
import { useLocale } from "../i18n/provider";
import type { WorkspaceProps } from "../pages/Workspace";
import { settingsPath, workspacePath } from "../routes";
import { visibleSettings } from "./settings";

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
        to={workspacePath(tenancy, org, workspace, "boards")}
        onClick={close}
      >
        <span aria-hidden="true">←</span> {t("settings.back")}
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
                  data-current-section={page === item.page || undefined}
                  to={settingsPath(tenancy, org, workspace, item.page)}
                  onClick={close}
                >
                  {t(item.key)}
                </NavLink>
              ))}
            </section>
          ) : null;
        })}
      </nav>
    </div>
  );
}
