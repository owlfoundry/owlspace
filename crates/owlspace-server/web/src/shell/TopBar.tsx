import type { ReactNode } from "react";
import { Button, Icon } from "../components/ui";
import type { Section } from "../routes";
import { navigation, Icon as NavIcon } from "./navigation";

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
  const item =
    navigation.find((item) => item.section === section) ??
    navigation.find(
      (item) =>
        item.section === (section === "credentials" ? "account" : "boards"),
    );
  const sectionTitle =
    section === "credentials"
      ? "Credentials"
      : section === "cards"
        ? "Card"
        : item?.label;
  return (
    <header className="topbar ui-topbar">
      <Button
        className="mobile-menu"
        variant="quiet"
        size="sm"
        aria-label="Open navigation menu"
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
            Reconnecting · Showing last loaded data
          </span>
        )}
        {actions}
        <Button
          variant="quiet"
          size="sm"
          className="topbar-search"
          aria-label="Search pages"
          icon={<Icon name="search" />}
          onClick={onSearch}
        />
      </div>
    </header>
  );
}
