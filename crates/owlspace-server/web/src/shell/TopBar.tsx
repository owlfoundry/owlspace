import { useLocale, type Key } from "../i18n/provider";
import type { Ref, ReactNode } from "react";
import { Button, Icon } from "../components/ui";
import type { Section } from "../routes";

export const sectionLabels = {
  inbox: "nav.inbox",
  boards: "nav.boards",
  cards: "nav.card",
  channels: "nav.channels",
  dms: "nav.dms",
  files: "nav.files",
  agents: "settings.agents",
  "for-agents": "nav.forAgents",
  settings: "settings",
} satisfies Record<Section, Key>;

export function TopBar({
  section,
  workspace,
  organization,
  title,
  onMenu,
  leading,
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
  onMenu?: (() => void) | undefined;
  leading?: ReactNode;
  expandToggle: Ref<HTMLButtonElement>;
  onExpand: () => void;
  onSearch: () => void;
  titleSlot?: Ref<HTMLSpanElement>;
  actionsSlot?: Ref<HTMLDivElement>;
}) {
  const { t } = useLocale();
  return (
    <TopBarFrame
      title={title ?? t(sectionLabels[section])}
      context={
        organization ? (
          <>
            <bdi>{workspace}</bdi> · <bdi>{organization}</bdi>
          </>
        ) : (
          <bdi>{workspace}</bdi>
        )
      }
      onMenu={onMenu}
      leading={leading}
      titleSlot={titleSlot}
      actionsSlot={actionsSlot}
      trailing={
        <>
          <Button
            className="topbar-search"
            variant="quiet"
            size="sm"
            aria-label={t("nav.searchPages")}
            aria-haspopup="dialog"
            tooltip={t("nav.openPalette")}
            icon={<Icon name="search" />}
            onClick={onSearch}
          />
          <Button
            className="sidebar-toggle sidebar-toggle--expand"
            ref={expandToggle}
            variant="quiet"
            size="sm"
            aria-label={t("appShell.expandSidebar")}
            aria-controls="work-sidebar"
            aria-expanded={false}
            tooltip={t("appShell.expandSidebar")}
            icon={<Icon name="sidebar" />}
            onClick={onExpand}
          />
        </>
      }
    />
  );
}

export function TopBarFrame({
  title,
  context,
  onMenu,
  leading,
  drawer,
  titleSlot,
  actionsSlot,
  trailing,
  inert,
}: {
  title: string;
  context?: ReactNode;
  onMenu?: (() => void) | undefined;
  leading?: ReactNode;
  drawer?: boolean;
  titleSlot?: Ref<HTMLSpanElement> | undefined;
  actionsSlot?: Ref<HTMLDivElement> | undefined;
  trailing?: ReactNode;
  inert?: boolean;
}) {
  const { t } = useLocale();
  return (
    <header className="topbar ui-topbar" inert={inert}>
      {onMenu && (
        <Button
          className="mobile-menu"
          variant="quiet"
          size="sm"
          aria-label={t("nav.open")}
          aria-haspopup="dialog"
          aria-expanded={drawer}
          icon={<Icon name="menu" />}
          onClick={onMenu}
        />
      )}
      {leading}
      <div className="topbar-context">
        {context && <div className="topbar-workspace">{context}</div>}
        <h1 className="topbar-heading">
          {titleSlot && (
            <span className="topbar-title-override" ref={titleSlot} />
          )}
          <span className="topbar-title-default">{title}</span>
        </h1>
      </div>
      {actionsSlot && <div className="topbar-page-actions" ref={actionsSlot} />}
      {trailing}
    </header>
  );
}
