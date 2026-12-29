import { Tooltip } from "../components/ui/Tooltip";
import { runtimeReader } from "./settings";
import { codeLabel } from "../i18n/labels";
import { sectionLabels } from "./TopBar";
import { useLocale } from "../i18n/provider";
import { discussionIdentity } from "../api/discussion-identity";
import {
  useId,
  useLayoutEffect,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { AgentLabel } from "../components/AgentLabel";
import { ActionMenu } from "../components/ui/ActionMenu";
import { NavLink, useLocation, useNavigate } from "react-router";
import type { Board, People } from "../api/boards";
import type { Schema } from "../api/session";
import { activeDm, isDm, setDmVisibility } from "../api/discussions";
import { useAction } from "../components/ui/action";
import { tagGroups } from "../api/channel-tags";
import { ChannelMetadata } from "../pages/discussions/ChannelMetadata";
import { AgentBadge, Avatar, Button, ErrorState, Icon } from "../components/ui";
import type { WorkspaceProps } from "../pages/Workspace";
import { agentRuntimeIcon } from "../pages/fleet/Runtime";
import { workspacePath, type Section } from "../routes";
import { SettingsCrossLinks, useSettingsEntry } from "./SettingsNav";
import { ThemePicker } from "../theme";
import { SidebarSearch } from "./ShellControls";
import { navigation, Icon as NavIcon } from "./navigation";

const navItem = (section: Section) =>
  navigation.find((item) => item.section === section);

function NavigationGroup({
  title,
  active,
  action,
  children,
}: {
  title: ReactNode;
  active: boolean;
  action?: ReactNode;
  children: ReactNode;
}) {
  const { t } = useLocale();
  const id = useId();
  const [selection, setSelection] = useState({ active, open: true });
  const open = selection.active === active ? selection.open : active;
  if (selection.active !== active) setSelection({ active, open });
  return (
    <div className="nav-group">
      <div className="nav-section-heading">
        <Button
          size="sm"
          variant="quiet"
          className="nav-disclosure"
          aria-label={t(open ? "inbox.collapse" : "inbox.expand")}
          aria-controls={id}
          aria-expanded={open}
          icon={<Icon name="chevron" />}
          onClick={() => setSelection({ active, open: !open })}
        />
        {title}
        {action}
      </div>
      <div id={id} hidden={!open}>
        {children}
      </div>
    </div>
  );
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
  workspaceAdmin,
  close,
  onSearch,
  onSignOut,
  signingOut,
  signOutNotice,
  accountActions,
  bottomActions,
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
  workspaceAdmin: boolean;
  close: () => void;
  onSearch: () => void;
  onSignOut: () => void;
  signingOut: boolean;
  signOutNotice: ReactNode;
  accountActions?: ReactNode;
  bottomActions?: ReactNode;
  collapse?: ReactNode;
}) {
  const { t } = useLocale();
  const to = (next: Section) => workspacePath(tenancy, org, workspace, next);
  const location = useLocation();
  const navigate = useNavigate();
  const hideDm = useAction();
  const currentRoute = useRef<string | null>(null);
  useLayoutEffect(() => {
    currentRoute.current = location.key;
    return () => {
      currentRoute.current = null;
    };
  }, [
    location.key,
    session.account_id,
    org.organization_id,
    workspace.workspace_id,
  ]);
  const state = useSettingsEntry(session.account_id);
  const allCards =
    section === "boards" &&
    !reference &&
    new URLSearchParams(location.search).get("scope") === "workspace";
  const activeBoard = reference;
  const [metadata, setMetadata] = useState<{
    id: string;
    mode: "rename" | "tags" | "settings";
  }>();
  const editable = discussions.find(
    (channel) => channel.id === metadata?.id && channel.can_manage,
  );
  const resource = (next: Section, label?: string, after?: ReactNode) => {
    const item = navItem(next);
    return (
      item &&
      allowed.has(next) && (
        <NavLink
          key={next}
          end
          className="nav-link"
          data-current-section={section === next || undefined}
          to={to(next)}
          onClick={close}
        >
          <NavIcon path={item.icon} />
          <span>{label ?? t(sectionLabels[next])}</span>
          {after}
        </NavLink>
      )
    );
  };
  function discussionGroup(direct: boolean) {
    const view = direct ? "dms" : "channels";
    const name = direct ? t("nav.dms") : t("nav.channels");
    const icon = navItem(view)?.icon ?? "";
    return (
      <NavigationGroup
        active={section === view}
        title={
          <NavLink to={to(view)} end onClick={close} className="nav-label">
            {name}
          </NavLink>
        }
        action={
          !direct &&
          canCreateChannel && (
            <Tooltip text={t("chat.createChannel")}>
              <NavLink
                className="nav-add"
                to={`${to(view)}?new=1`}
                onClick={close}
                aria-label={t("chat.createChannel")}
              >
                <Icon name="plus" />
              </NavLink>
            </Tooltip>
          )
        }
      >
        {direct && <ErrorState error={hideDm.error} />}
        {discussions
          .filter((channel) =>
            direct ? activeDm(channel) : !isDm(channel.kind),
          )
          .map((channel) => {
            const identity = discussionIdentity(
              channel,
              session.account_id,
              people,
              t,
            );
            const agentIcon =
              channel.kind === "dm"
                ? agentRuntimeIcon(identity.harness)
                : undefined;
            return (
              <div
                key={channel.id}
                className={
                  direct
                    ? "nav-dm-row"
                    : channel.can_manage
                      ? "nav-channel-row"
                      : undefined
                }
              >
                <Tooltip
                  text={
                    channel.kind === "dm"
                      ? t("identity.agentName", { name: identity.name })
                      : identity.name
                  }
                >
                  <NavLink
                    end
                    className={direct ? "nav-link nav-dm-link" : "nav-link"}
                    data-current-section={
                      (section === view && reference === channel.id) ||
                      undefined
                    }
                    to={`${to(view)}/${channel.id}`}
                    onClick={close}
                  >
                    {direct ? (
                      <span className="nav-avatar">
                        {channel.kind === "dm" ? (
                          <AgentBadge
                            name={identity.name}
                            status={identity.presence}
                            {...agentIcon}
                          />
                        ) : (
                          <Avatar
                            name={identity.name}
                            src={identity.avatarUrl}
                          />
                        )}
                        {channel.kind === "human_dm" && (
                          <i
                            className={`presence-dot presence-dot--${identity.presence}`}
                            role="img"
                            aria-label={codeLabel(t, identity.presence)}
                          />
                        )}
                      </span>
                    ) : channel.kind === "private" ? (
                      <Icon name="lock" />
                    ) : (
                      <NavIcon path={icon} />
                    )}
                    <span>
                      <bdi>{identity.name}</bdi>
                    </span>
                    {channel.kind === "dm" && <AgentLabel />}
                    {channel.has_unread_mention ? (
                      <bdi
                        className="nav-cue"
                        aria-label={t("common.unreadMention")}
                      >
                        @
                      </bdi>
                    ) : (
                      channel.has_unread && (
                        <span
                          className="nav-cue-dot"
                          role="img"
                          aria-label={t("common.unread")}
                        />
                      )
                    )}
                  </NavLink>
                </Tooltip>
                {direct && (
                  <Button
                    variant="quiet"
                    size="sm"
                    className="nav-dm-hide"
                    disabled={hideDm.pending}
                    aria-label={t("discussions.hideDm", {
                      name: identity.name,
                    })}
                    title={t("discussions.hideDm", { name: identity.name })}
                    icon={<Icon name="close" />}
                    onClick={() =>
                      void hideDm.run(async () => {
                        const route = currentRoute.current;
                        await setDmVisibility(
                          {
                            org: org.organization_id,
                            workspace: workspace.workspace_id,
                            channel: channel.id,
                          },
                          session.account_id,
                          {
                            hidden: true,
                            through_seq: channel.last_message_seq,
                          },
                        );
                        if (
                          route &&
                          currentRoute.current === route &&
                          section === "dms" &&
                          reference === channel.id
                        ) {
                          void navigate(to("dms"));
                        }
                      })
                    }
                  />
                )}
                {!direct && channel.can_manage && (
                  <div className="nav-channel-action">
                    <ActionMenu
                      label={t("chat.channelActions", { name: identity.name })}
                    >
                      {!channel.is_default && (
                        <Button
                          variant="quiet"
                          onClick={() =>
                            setMetadata({ id: channel.id, mode: "rename" })
                          }
                        >
                          {t("chat.renameChannel")}
                        </Button>
                      )}
                      <Button
                        variant="quiet"
                        onClick={() =>
                          setMetadata({ id: channel.id, mode: "tags" })
                        }
                      >
                        {t("chat.manageTags")}
                      </Button>
                      <Button
                        variant="quiet"
                        onClick={() =>
                          setMetadata({ id: channel.id, mode: "settings" })
                        }
                      >
                        {t("chat.settings")}
                      </Button>
                    </ActionMenu>
                  </div>
                )}
              </div>
            );
          })}
      </NavigationGroup>
    );
  }
  return (
    <>
      <div className="sidebar-brand">
        {switcher}
        {collapse}
      </div>
      <SidebarSearch onClick={onSearch} />
      <nav className="workspace-nav" aria-label={t("nav.workspace")}>
        {resource(
          "inbox",
          t("nav.inbox"),
          unread > 0 ? (
            <bdi
              className="inbox-count"
              aria-label={t("nav.unreadGroups", { count: unread })}
            >
              {unread}
            </bdi>
          ) : null,
        )}
        <NavLink
          end
          className="nav-link"
          aria-label={t("nav.allCards")}
          aria-current={allCards ? "page" : false}
          data-current-section={allCards || undefined}
          to={`${to("boards")}?scope=workspace`}
          onClick={close}
        >
          <NavIcon path="M3 4h12v10H3zM6 7h6m-6 3h4" />
          <span>{t("nav.allCards")}</span>
        </NavLink>
        {resource("files", t("nav.files"))}
        {runtimeReader({ org, workspace }) &&
          resource("agents", t("settings.agents"))}
        <div className="nav-scroll-groups">
          <NavigationGroup
            active={(section === "boards" && !allCards) || section === "cards"}
            title={
              <NavLink
                className="nav-label"
                to={to("boards")}
                state={{ boardDirectory: true }}
                onClick={close}
              >
                {t("nav.boards")}
              </NavLink>
            }
          >
            {boards.map((board) => (
              <Tooltip text={board.name} key={board.id}>
                <NavLink
                  end
                  className="nav-link"
                  data-current-section={
                    (section === "boards" && activeBoard === board.id) ||
                    undefined
                  }
                  to={`${to("boards")}/${board.id}`}

                  onClick={close}
                >
                  <NavIcon path={navItem("boards")?.icon ?? ""} />
                  <span>{board.name}</span>
                </NavLink>
              </Tooltip>
            ))}
          </NavigationGroup>
          {discussionGroup(false)}
          {discussionGroup(true)}
        </div>
      </nav>
      <SidebarAccount
        {...{
          session,
          accountPath: "/account",
          state,
          close,
          onSignOut,
          signingOut,
          signOutNotice,
          accountActions,
        }}
      >
        <div className="sidebar-footer-links">
          <SettingsCrossLinks
            {...{ tenancy, org, workspace, state, close }}
            exclude="personal"
          />
          {bottomActions}
        </div>
      </SidebarAccount>
      {metadata && editable && (
        <ChannelMetadata
          key={`${metadata.id}:${metadata.mode}`}
          path={{
            org: org.organization_id,
            workspace: workspace.workspace_id,
            channel: editable.id,
          }}
          account={session.account_id}
          admin={workspaceAdmin}
          mode={metadata.mode}
          people={people}
          suggestions={tagGroups(discussions).map(({ tag }) => tag)}
          close={() => setMetadata(undefined)}
        />
      )}
    </>
  );
}

export function SidebarAccount({
  session,
  accountPath,
  state,
  close,
  onSignOut,
  signingOut,
  signOutNotice,
  accountActions,
  children,
}: {
  session: Schema<"SessionContext">;
  accountPath: string | undefined;
  state: unknown;
  close?: () => void;
  onSignOut: () => void;
  signingOut: boolean;
  signOutNotice: ReactNode;
  accountActions?: ReactNode;
  children?: ReactNode;
}) {
  const { t } = useLocale();
  return (
    <footer className="sidebar-bottom">
      {children}
      <div className="profile-row">
        {accountPath ? (
          <NavLink
            className="profile-link"
            to={accountPath}
            state={state}
            onClick={close}
            aria-label={t("settings.personal")}
          >
            <Avatar name={session.display_name} src={session.avatar_url} />
            <span>
              <strong dir="auto">{session.display_name}</strong>
              <small>{t("settings.personal")}</small>
            </span>
          </NavLink>
        ) : (
          <div className="profile-link">
            <Avatar name={session.display_name} src={session.avatar_url} />
            <span>
              <strong>{session.display_name}</strong>
              <small>{session.email}</small>
            </span>
          </div>
        )}
        <ActionMenu label={t("nav.account")}>
          {accountActions}
          <div
            className="theme-menu"
            onClick={(event) => event.stopPropagation()}
          >
            <ThemePicker compact />
          </div>
          <Button
            variant="quiet"
            size="sm"
            aria-label={t("nav.signOut")}
            pending={signingOut}
            icon={<Icon name="logout" />}
            onClick={onSignOut}
          >
            {t("nav.signOut")}
          </Button>
        </ActionMenu>
      </div>
      {signOutNotice}
    </footer>
  );
}
