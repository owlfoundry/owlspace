import type { ReactNode } from "react";
import { NavLink, useLocation } from "react-router";
import type { Board, People } from "../api/boards";
import type { Schema } from "../api/session";
import { isDm } from "../api/discussions";
import { Avatar, Button, Icon, Kbd } from "../components/ui";
import type { WorkspaceProps } from "../pages/Workspace";
import { workspacePath, type Section } from "../routes";
import { ThemePicker } from "../theme";
import { navigation, Icon as NavIcon } from "./navigation";

const navItem = (section: Section) =>
  navigation.find((item) => item.section === section);

export function discussionIdentity(
  channel: Schema<"Channel">,
  account: string,
  people: People,
) {
  if (channel.kind === "dm") {
    const agent = people.agents.find(
      (item) => item.agent_id === channel.dm_agent_id,
    );
    return {
      name: agent?.name ?? "Agent DM",
      presence: agent?.presence ?? "unknown",
    };
  }
  if (channel.kind === "human_dm") {
    const peer =
      channel.human_low_account_id === account
        ? channel.human_high_account_id
        : channel.human_low_account_id;
    const member = people.roster.find((person) => person.account_id === peer);
    return {
      name: member?.display_name ?? "Human DM",
      presence: member?.presence ?? "unknown",
    };
  }
  return { name: channel.name ?? "Channel", presence: "unknown" };
}

export function Sidebar({
  org,
  workspace,
  tenancy,
  section,
  reference,
  session,
  unread,
  boards,
  discussions,
  people,
  switcher,
  allowed,
  canCreateChannel,
  canOpenDm,
  surfaceLinks,
  close,
  onSearch,
  onSignOut,
  signingOut,
  signOutNotice,
  collapse,
}: WorkspaceProps & {
  section: Section;
  reference: string | undefined;
  session: Schema<"SessionContext">;
  unread: number;
  boards: Board[];
  discussions: Schema<"ChannelSummary">[];
  people: People;
  switcher: ReactNode;
  allowed: ReadonlySet<Section>;
  canCreateChannel: boolean;
  canOpenDm: boolean;
  surfaceLinks: { href: string; label: string; surface_id: string }[];
  close: () => void;
  onSearch: () => void;
  onSignOut: () => void;
  signingOut: boolean;
  signOutNotice: ReactNode;
  collapse?: ReactNode;
}) {
  const to = (next: Section) => workspacePath(tenancy, org, workspace, next);
  const location = useLocation();
  const allCards =
    section === "boards" &&
    !reference &&
    new URLSearchParams(location.search).get("scope") === "workspace";
  const activeBoard = reference;
  const activeChannel =
    reference ?? discussions.find((channel) => channel.is_default)?.id;
  const resource = (next: Section, label?: string, after?: ReactNode) => {
    const item = navItem(next);
    return (
      item &&
      allowed.has(next) && (
        <NavLink
          key={next}
          end
          className="nav-link"
          data-current-section={
            section === next ||
            (section === "credentials" && next === "account") ||
            undefined
          }
          title={label ?? item.label}
          to={to(next)}
          onClick={close}
        >
          <NavIcon path={item.icon} />
          <span>{label ?? item.label}</span>
          {after}
        </NavLink>
      )
    );
  };
  function discussionGroup(direct: boolean) {
    const view = direct ? "dms" : "channels";
    const name = direct ? "Direct messages" : "Channels";
    const canCreate = direct ? canOpenDm : canCreateChannel;
    const icon = navItem(view)?.icon ?? "";
    return (
      <div className="nav-group">
        <div className="nav-section-heading">
          <NavLink to={to(view)} onClick={close} className="nav-label">
            {name}
          </NavLink>
          {canCreate && (
            <NavLink
              className="nav-add"
              to={`${to(view)}?new=1`}
              onClick={close}
              aria-label={direct ? "Open direct message" : "Create Channel"}
              title={direct ? "Open direct message" : "Create Channel"}
            >
              <Icon name="plus" />
            </NavLink>
          )}
        </div>
        {discussions
          .filter((channel) => isDm(channel.kind) === direct)
          .map((channel) => {
            const identity = discussionIdentity(
              channel,
              session.account_id,
              people,
            );
            return (
              <NavLink
                end
                className="nav-link"
                key={channel.id}
                title={identity.name}
                data-current-section={
                  (section === view && activeChannel === channel.id) ||
                  undefined
                }
                to={`${to(view)}/${channel.id}`}
                onClick={close}
              >
                {direct ? (
                  <span
                    className={`presence-dot presence-dot--${identity.presence}`}
                    role="img"
                    aria-label={identity.presence}
                  />
                ) : (
                  <NavIcon path={icon} />
                )}
                <span>{identity.name}</span>
                {channel.has_unread_mention ? (
                  <bdi className="nav-cue" aria-label="Unread mention">
                    @
                  </bdi>
                ) : (
                  channel.has_unread && (
                    <span
                      className="nav-cue-dot"
                      role="img"
                      aria-label="Unread"
                    />
                  )
                )}
              </NavLink>
            );
          })}
      </div>
    );
  }
  return (
    <>
      <div className="sidebar-brand">
        {switcher}
        {collapse}
      </div>
      <button
        className="search-trigger"
        type="button"
        aria-label="Open command palette"
        onClick={onSearch}
      >
        <Icon name="search" />
        <span>Go to…</span>
        <Kbd>
          {/Mac|iPhone|iPad/.test(navigator.platform) ? "⌘ K" : "Ctrl K"}
        </Kbd>
      </button>
      <nav className="workspace-nav" aria-label="Workspace navigation">
        {resource(
          "inbox",
          "Inbox",
          unread > 0 ? (
            <bdi className="inbox-count" aria-label={`${unread} unread groups`}>
              {unread}
            </bdi>
          ) : null,
        )}
        <div className="nav-group">
          <div className="nav-section-heading">
            <NavLink className="nav-label" to={to("boards")} onClick={close}>
              Boards
            </NavLink>
          </div>
          <NavLink
            end
            className="nav-link"
            aria-label="All cards"
            aria-current={allCards ? "page" : false}
            data-current-section={allCards || undefined}
            to={`${to("boards")}?scope=workspace`}
            onClick={close}
          >
            <NavIcon path="M3 4h12v10H3zM6 7h6m-6 3h4" />
            <span>All cards</span>
          </NavLink>
          {boards.map((board) => (
            <NavLink
              end
              className="nav-link"
              data-current-section={
                (section === "boards" && activeBoard === board.id) || undefined
              }
              to={`${to("boards")}/${board.id}`}
              key={board.id}
              title={board.name}
              onClick={close}
            >
              <NavIcon path={navItem("boards")?.icon ?? ""} />
              <span>{board.name}</span>
            </NavLink>
          ))}
        </div>
        {discussionGroup(false)}
        {discussionGroup(true)}
        <div className="nav-group">
          <div className="nav-section-heading">
            <span className="nav-label">Workspace</span>
          </div>
          {resource("files")}
          {resource("automation")}
          {resource("fleet")}
          {resource("webhooks", "Webhooks")}
          {resource("overview", "Overview")}
          {resource("members", "Members")}
          {resource("settings", "Settings")}
          {surfaceLinks.map((surface) => (
            <a
              className="nav-link"
              key={surface.surface_id}
              href={surface.href}
              title={surface.label}
            >
              <NavIcon path="M5 12l8-8M7 4h6v6 M13 12v3H3V5h3" />
              <span>{surface.label}</span>
            </a>
          ))}
        </div>
      </nav>
      <footer className="sidebar-bottom">
        <div className="theme-row">
          <span>Theme</span>
          <ThemePicker compact />
        </div>
        <div className="profile-row">
          <NavLink
            className="profile-link"
            to={to("account")}
            onClick={close}
            aria-label="Account and theme"
          >
            <Avatar name={session.display_name} />
            <span>
              <strong>{session.display_name}</strong>
              <small>{session.email}</small>
            </span>
          </NavLink>
          <Button
            variant="quiet"
            size="sm"
            className="logout"
            aria-label="Sign out"
            title="Sign out"
            pending={signingOut}
            icon={<Icon name="logout" />}
            onClick={onSignOut}
          />
        </div>
        {signOutNotice}
      </footer>
    </>
  );
}
