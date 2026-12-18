import { useLocale, type Key } from "../i18n/provider";
import type { Ref } from "react";
import { Button, Icon } from "../components/ui";
import type { Section } from "../routes";

export const sectionLabels = {
  inbox: "nav.inbox",
  boards: "nav.boards",
  cards: "nav.card",
  channels: "nav.channels",
  dms: "nav.dms",
  files: "nav.files",
  "for-agents": "nav.forAgents",
  settings: "settings",
} satisfies Record<Section, Key>;

export function TopBar({
  section,
  workspace,
  organization,
  title,
  onMenu,
  expandToggle,
  onExpand,
  onSearch,
  titleSlot,
  actionsSlot,
}: {
  section: Section;
  workspace: string;
  organization: string | undefined;
  title?: string | undefined;
  onMenu: () => void;
  expandToggle: Ref<HTMLButtonElement>;
  onExpand: () => void;
  onSearch: () => void;
  titleSlot?: Ref<HTMLSpanElement>;
  actionsSlot?: Ref<HTMLDivElement>;
}) {
  const { t } = useLocale();
  const destination = title ?? t(sectionLabels[section]);
  return (
    <header className="topbar ui-topbar">
      <Button
        className="mobile-menu"
        variant="quiet"
        size="sm"
        aria-label={t("nav.open")}
        aria-haspopup="dialog"
        icon={<Icon name="menu" />}
        onClick={onMenu}
      />
      <Button
        className="sidebar-toggle sidebar-toggle--expand"
        ref={expandToggle}
        variant="quiet"
        size="sm"
        aria-label={t("appShell.expandSidebar")}
        aria-controls="work-sidebar"
        aria-expanded={false}
        title={t("appShell.expandSidebar")}
        icon={<Icon name="sidebar" />}
        onClick={onExpand}
      />
      <Button
        className="topbar-search"
        variant="quiet"
        size="sm"
        aria-label={t("nav.searchPages")}
        aria-haspopup="dialog"
        title={t("nav.openPalette")}
        icon={<Icon name="search" />}
        onClick={onSearch}
      />
      <div className="topbar-context">
        <span
          className="topbar-workspace"
          title={organization ? `${workspace} · ${organization}` : workspace}
        >
          <bdi>{workspace}</bdi>
          {organization && (
            <>
              {" "}
              · <bdi>{organization}</bdi>
            </>
          )}
        </span>
        {titleSlot && (
          <span className="topbar-title-override" ref={titleSlot} />
        )}
        <strong className="topbar-title-default" title={destination}>
          {destination}
        </strong>
      </div>
      {actionsSlot && <div className="topbar-page-actions" ref={actionsSlot} />}
    </header>
  );
}
