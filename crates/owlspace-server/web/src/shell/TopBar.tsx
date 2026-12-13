import { useLocale, type Key } from "../i18n/provider";
import type { ReactNode } from "react";
import { Button, Icon } from "../components/ui";
import type { Section } from "../routes";
import { navigation, Icon as NavIcon } from "./navigation";

export const sectionLabels = {
  inbox: "nav.inbox",
  boards: "nav.boards",
  cards: "nav.card",
  channels: "nav.channels",
  dms: "nav.dms",
  files: "nav.files",
  settings: "settings",
  credentials: "settings.credentials",
  overview: "workspace.workspaceOverview",
  fleet: "settings.agents",
  members: "settings.members",
  automation: "settings.automation",
  webhooks: "settings.webhooks",
  account: "settings.account",
} satisfies Record<Section, Key>;

export function TopBar({
  section,
  workspace,
  title,
  reconnecting,
  onMenu,
  onSearch,
  actions,
}: {
  section: Section;
  workspace: string;
  title?: string | undefined;
  reconnecting: boolean;
  onMenu: () => void;
  onSearch: () => void;
  actions?: ReactNode;
}) {
  const { t } = useLocale();
  const item =
    navigation.find((item) => item.section === section) ??
    navigation.find(
      (item) =>
        item.section === (section === "credentials" ? "account" : "boards"),
    );
  const sectionTitle = t(sectionLabels[section]);
  return (
    <header className="topbar ui-topbar">
      <Button
        className="mobile-menu"
        variant="quiet"
        size="sm"
        aria-label={t("nav.open")}
        onClick={onMenu}
      >
        <NavIcon path="M3 5h12 M3 9h12 M3 13h12" />
      </Button>
      <div className="topbar-context">
        {item && <NavIcon path={item.icon} />}
        <span className="topbar-workspace">{workspace}</span>
        <span className="topbar-divider" aria-hidden="true">
          /
        </span>
        <strong title={title ?? sectionTitle}>{title ?? sectionTitle}</strong>
      </div>
      <div className="topbar-actions">
        {reconnecting && (
          <span className="connection-state" role="status">
            {t("nav.reconnecting")}
          </span>
        )}
        {actions}
        <Button
          variant="quiet"
          size="sm"
          className="topbar-search"
          aria-label={t("nav.searchPages")}
          icon={<Icon name="search" />}
          onClick={onSearch}
        />
      </div>
    </header>
  );
}
