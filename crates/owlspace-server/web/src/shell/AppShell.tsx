import { useWindowControlsOverlay } from "../platform/window-mode";
import { DesktopNavigation, WindowTitlebar } from "./WindowChrome";
import { WorkspaceProjection } from "./WorkspaceProjection";
import {
  NavigationGuard,
  WorkNavigationGuard,
  useShellGuard,
} from "./NavigationGuard";
import { WorkBarSlots } from "./WorkBar";
import { workspaceCapabilities } from "../api/capabilities";
import { useLocale, type Translate } from "../i18n/provider";
import { useSettingsEntry } from "./SettingsNav";
import {
  runtimeReader,
  scopeLabels,
  settingScopes,
  visibleSettings,
} from "./settings";
import { useQueries, useQuery } from "@tanstack/react-query";
import { useEffect, useRef, useState, type ReactNode } from "react";
import { useLocation, useNavigate } from "react-router";
import { type Schema } from "../api/session";
import {
  boardsOptions,
  cardsOptions,
  columnsOptions,
  usePeople,
} from "../api/boards";
import { codeLabel } from "../i18n/labels";
import { WorkHistory, useWorkHistory, workScroll } from "./WorkHistory";
import { channelsOptions, channelPolicyOptions } from "../api/discussions";
import { readable } from "../api/workspace";
import { useWorkspaceSocket } from "../api/ws";
import { useInboxBadge } from "../api/inbox";
import { CommandPalette, type Command } from "../components/ui/CommandPalette";
import { FragmentLink } from "../components/FragmentLink";
import { Button, Dialog, ErrorState } from "../components/ui";
import { useAction } from "../components/ui/action";
import { signOut } from "../pages/Auth";
import {
  CreateOrganization,
  CreateWorkspace,
  canManageWorkspace,
  isReadOnly,
  type WorkspaceProps,
} from "../pages/Workspace";
import {
  settingsTargetPath,
  type SettingsTarget,
  type Tenancy,
  type Org,
  type Workspace,
  workspacePath,
  type Section,
} from "../routes";
import { Sidebar } from "./Sidebar";
import { discussionIdentity } from "../api/discussion-identity";
import { WorkspaceSwitcher } from "./WorkspaceSwitcher";
import { commandPaletteShortcut } from "./keyboard";
import { TopBar, sectionLabels } from "./TopBar";
import { navigation } from "./navigation";
import { Icon } from "../components/ui";
import type { IconName } from "../components/ui/Icon";
import {
  ConnectionStatus,
  SkipLink,
  useCloseDrawerOnDesktop,
} from "./ShellControls";

import {
  accountSurfaces,
  organizationBadges,
  organizationSidebarSurfaces,
  paletteSurfaces,
  sameOriginPath,
  surfaceLinks,
} from "./extension-surfaces";
import { SurfaceActions } from "./SurfaceActions";

function storedDismissal(id: string) {
  try {
    return localStorage.getItem(`owlspace.notice.${id}`) === "dismissed";
  } catch {
    return false;
  }
}

export function Notices({
  notices,
  openExternal,
}: {
  notices: Schema<"DeploymentNotice">[];
  openExternal?: (_path: string) => void;
}) {
  const { t } = useLocale();
  const [hidden, setHidden] = useState(() => new Set<string>());
  return (
    <>
      {notices
        .filter(
          ({ dismissible, notice_id }) =>
            !dismissible ||
            (!hidden.has(notice_id) && !storedDismissal(notice_id)),
        )
        .map((notice) => {
          const href = sameOriginPath(notice.href);
          const severity =
            notice.severity === "warning" || notice.severity === "critical"
              ? notice.severity
              : "info";
          const label = t(`notices.${severity}`);
          return (
            <aside
              aria-label={label}
              className={`notice deployment-notice deployment-notice--${severity}`}
              key={notice.notice_id}
            >
              <div aria-live={severity === "critical" ? "assertive" : "polite"}>
                <strong className="deployment-notice-label">{label}</strong>{" "}
                {notice.message}{" "}
                {href &&
                  (openExternal ? (
                    <a
                      href={href}
                      onClick={(event) => {
                        event.preventDefault();
                        openExternal(href);
                      }}
                    >
                      {t("common.learnMore")}
                    </a>
                  ) : (
                    <FragmentLink href={href}>
                      {t("common.learnMore")}
                    </FragmentLink>
                  ))}
              </div>
              {notice.dismissible && (
                <Button
                  variant="quiet"
                  aria-label={t("common.dismissNotice")}
                  onClick={() => {
                    try {
                      localStorage.setItem(
                        `owlspace.notice.${notice.notice_id}`,
                        "dismissed",
                      );
                    } catch {
                      /* Dismiss in the current view. */
                    }
                    setHidden(
                      (previous) => new Set([...previous, notice.notice_id]),
                    );
                  }}
                >
                  ×
                </Button>
              )}
            </aside>
          );
        })}
    </>
  );
}

export function settingsCommands(
  t: Translate,
  tenancy: Tenancy,
  org: Org | undefined,
  workspace: Workspace | undefined,
  open: (_path: string) => void,
): Command[] {
  return settingScopes.flatMap((scope) => {
    if (
      (scope === "organization" && !org) ||
      (scope === "workspace" && (!org || !workspace))
    )
      return [];
    return visibleSettings(scope, { org, workspace }).map(([page, label]) => ({
      label: t(label),
      scope: t(scopeLabels[scope]),
      icon: "settings",
      run: () =>
        open(
          settingsTargetPath(tenancy, {
            scope,
            page,
            org,
            workspace,
          } as SettingsTarget),
        ),
    }));
  });
}

export function AppShell({
  org,
  workspace,
  tenancy,
  section,
  reference,
  capabilities,
  session,
  children,
}: WorkspaceProps & {
  section: Section;
  reference: string | undefined;
  capabilities: Schema<"CapabilitiesResponse">;
  session: Schema<"SessionContext">;
  children: ReactNode;
}) {
  const navigate = useNavigate();
  const { t } = useLocale();
  const authority = workspaceCapabilities(org, workspace);
  const work = [
    "boards",
    "cards",
    "channels",
    "dms",
    "files",
    "agents",
    "inbox",
  ].includes(section);
  const [barTitle, setBarTitle] = useState<HTMLSpanElement | null>(null);
  const [barActions, setBarActions] = useState<HTMLDivElement | null>(null);
  const where = useLocation();
  const settingsEntry = useSettingsEntry(session.account_id);
  const titlebar = useWindowControlsOverlay();
  const [collapsed, setCollapsed] = useState(false);
  const [drawer, setDrawer] = useState(false);
  useEffect(() => setDrawer(false), [where.key]);
  const expandToggle = useRef<HTMLButtonElement>(null);
  const collapseToggle = useRef<HTMLButtonElement>(null);
  useCloseDrawerOnDesktop(
    drawer,
    setDrawer,
    collapsed ? expandToggle : collapseToggle,
  );
  function toggleSidebar(next: boolean) {
    setCollapsed(next);
    requestAnimationFrame(() =>
      (next ? expandToggle : collapseToggle).current?.focus(),
    );
  }
  const [palette, setPalette] = useState(false);
  const [paletteInitialQuery, setPaletteInitialQuery] = useState("");
  const history = useWorkHistory(
    session.account_id,
    org.organization_id,
    workspace.workspace_id,
  );
  const restore = history.restore;
  useEffect(() => {
    if (restore?.kind === "search") {
      const content = workScroll();
      if (content) content.scrollTop = restore.scrollTop;
      setPaletteInitialQuery(restore.query);
      setPalette(true);
    } else {
      setPaletteInitialQuery("");
      setPalette(false);
    }
  }, [restore, where.key, session.account_id]);
  const [creation, setCreation] = useState<{
    scope: "organization" | "workspace";
    routeKey: string;
    organizationId: string;
  }>();
  useEffect(() => setCreation(undefined), [where.key]);
  const scope = { org: org.organization_id, workspace: workspace.workspace_id };
  const { reconnecting, interruptedAt } = useWorkspaceSocket(
    scope.org,
    scope.workspace,
  );
  const unread = useInboxBadge(
    scope.org,
    scope.workspace,
    session.account_id,
    !!capabilities.web_push_vapid_public_key,
  );
  const boards = readable(useQuery(boardsOptions(scope))) ?? [];
  const channels = useQuery(channelsOptions(scope));
  const discussions = readable(channels) ?? [];
  const people = usePeople(scope);
  const workspaceWrite = authority.workspaceWrite;
  const policy = readable(
    useQuery({ ...channelPolicyOptions(scope), enabled: workspaceWrite }),
  );
  const canCreateChannel =
    workspaceWrite &&
    (canManageWorkspace(org, workspace) ||
      policy?.public === "members_and_admins" ||
      policy?.private === "members_and_admins");
  const quickCards = useQuery({ ...cardsOptions(scope), enabled: palette });
  const searchableCards = readable(quickCards) ?? [];
  const quickColumns = useQueries({
    queries: [...new Set(searchableCards.map(({ board_id }) => board_id))].map(
      (id) => ({
        ...columnsOptions(scope, id),
        enabled: palette,
      }),
    ),
  });
  const columnNames = new Map(
    quickColumns.flatMap((query) =>
      (readable(query) ?? []).map(({ id, name }) => [id, name] as const),
    ),
  );
  const boardNames = new Map(boards.map(({ id, name }) => [id, name]));
  const logout = useAction();
  const guard = useShellGuard(logout.pending);
  const allowCreate = authority.organizationWrite;
  const activeCreation =
    creation?.routeKey === where.key &&
    creation.organizationId === org.organization_id
      ? creation.scope
      : undefined;
  function startCreation(scope: "organization" | "workspace") {
    setDrawer(false);
    setCreation({
      scope,
      routeKey: where.key,
      organizationId: org.organization_id,
    });
  }
  const startCreateOrg = () => startCreation("organization");
  const startCreateWorkspace = () => startCreation("workspace");
  const closeCreation = () => setCreation(undefined);
  const links = surfaceLinks(capabilities.surfaces);
  const sidebarLinks = organizationSidebarSurfaces(links, org);
  const badges = organizationBadges(
    capabilities.organization_badges,
    session.organizations,
  );
  const open = (path: string, state?: unknown) => {
    if (guard.locked) return;
    setDrawer(false);
    void navigate(path, { state });
  };
  useEffect(() => {
    const keydown = (event: KeyboardEvent) => {
      if (
        !guard.locked &&
        commandPaletteShortcut(
          event,
          Array.from(
            document.querySelectorAll<HTMLDialogElement>("dialog[open]"),
            (dialog) => dialog.dataset.dialogKind,
          ),
        )
      ) {
        event.preventDefault();
        setDrawer(false);
        setPaletteInitialQuery("");
        setPalette((value) => !value);
      }
    };
    window.addEventListener("keydown", keydown);
    return () => window.removeEventListener("keydown", keydown);
  }, [guard.locked]);
  const availableNavigation = navigation.filter(({ section }) =>
    section === "agents"
      ? runtimeReader({ org, workspace })
      : ["boards", "inbox", "channels", "dms", "files"].includes(section),
  );
  const navigationIcon: Partial<Record<Section, IconName>> = {
    boards: "boards",
    inbox: "inbox",
    channels: "chat",
    dms: "chat",
    files: "folder",
    agents: "bot",
  };
  const commands: Command[] = [
    ...availableNavigation.map(({ section }) => ({
      label: t(sectionLabels[section]),
      scope: t("workspace"),
      icon: navigationIcon[section] ?? "sidebar",
      run: () => open(workspacePath(tenancy, org, workspace, section)),
    })),
    ...boards.map((board) => ({
      label: board.name,
      scope: t("nav.boards"),
      icon: "boards" as const,
      run: () =>
        open(`${workspacePath(tenancy, org, workspace, "boards")}/${board.id}`),
    })),
    ...searchableCards.map((card) => ({
      label: `#${card.card_number} ${card.title}`,
      scope: t("boardSettings.cards"),
      icon: "cards" as const,
      detail: [
        boardNames.get(card.board_id),
        columnNames.get(card.column_id) ?? codeLabel(t, card.category),
      ]
        .filter(Boolean)
        .join(" / "),
      run: (query: string) => {
        if (guard.locked) return;
        history.open(
          `${workspacePath(tenancy, org, workspace, "cards")}/${card.id}`,
          { kind: "search", query },
        );
      },
    })),
    ...settingsCommands(t, tenancy, org, workspace, (path) =>
      open(path, settingsEntry),
    ),
    ...org.workspaces
      .filter((ws) => ws.workspace_id !== workspace.workspace_id)
      .map((ws) => ({
        label: ws.name,
        scope: org.name,
        icon: "building" as const,
        run: () => open(workspacePath(tenancy, org, ws)),
      })),
    ...(tenancy === "multi_organization"
      ? [
          {
            label: t("workspace.createOrganization"),
            scope: t("settings.organization"),
            icon: "plus" as const,
            run: startCreateOrg,
          },
        ]
      : []),
    ...(allowCreate
      ? [
          {
            label: t("workspace.createWorkspace"),
            scope: org.name,
            icon: "plus" as const,
            run: startCreateWorkspace,
          },
        ]
      : []),
    ...paletteSurfaces(links, org, workspace).map(({ label, href, scope }) => ({
      label,
      scope: t(scopeLabels[scope === "account" ? "personal" : scope]),
      run: () => guard.openExternal(href),
    })),
  ];
  const title =
    section === "boards"
      ? !reference &&
        new URLSearchParams(where.search).get("scope") === "workspace"
        ? t("nav.allCards")
        : boards.find((item) => item.id === reference)?.name
      : section === "channels" || section === "dms"
        ? (() => {
            const showDirectory = Boolean(
              where.state &&
              typeof where.state === "object" &&
              "conversationDirectory" in where.state,
            );
            const channel = discussions.find(
              (item) =>
                item.id === reference ||
                (!reference &&
                  !showDirectory &&
                  section === "channels" &&
                  item.is_default),
            );
            if (!channel) return;
            const { name } = discussionIdentity(
              channel,
              session.account_id,
              people,
              t,
            );
            return section === "channels" ? `#${name}` : name;
          })()
        : undefined;
  const search = () => {
    setDrawer(false);
    setPaletteInitialQuery("");
    setPalette(true);
  };
  const accountMenu = {
    session,
    onSignOut: () => guard.run(() => void logout.run(signOut)),
    signingOut: logout.pending,
    signOutNotice: <ErrorState error={logout.error} />,
  };
  const menu = (mobile = false) => (
    <Sidebar
      org={org}
      workspace={workspace}
      tenancy={tenancy}
      section={section}
      reference={reference}
      {...accountMenu}
      accountActions={
        <SurfaceActions
          links={accountSurfaces(links)}
          open={guard.openExternal}
        />
      }
      bottomActions={
        <SurfaceActions
          links={sidebarLinks}
          open={guard.openExternal}
          className="nav-link"
        />
      }
      boards={boards}
      discussions={discussions}
      people={people}
      unread={unread ?? 0}
      canCreateChannel={canCreateChannel}
      allowed={new Set(availableNavigation.map((item) => item.section))}
      close={() => setDrawer(false)}
      onSearch={search}
      switcher={
        <WorkspaceSwitcher
          org={org}
          workspace={workspace}
          tenancy={tenancy}
          organizations={session.organizations}
          sidebarLinks={sidebarLinks}
          badges={badges}
          openSurface={guard.openExternal}
          allowCreate={allowCreate}
          inbox={section === "inbox"}
          open={open}
          createOrg={startCreateOrg}
          create={startCreateWorkspace}
        />
      }
      collapse={
        !mobile &&
        titlebar !== "standalone" && (
          <Button
            variant="quiet"
            size="sm"
            className="sidebar-toggle"
            ref={collapseToggle}
            aria-label={t("appShell.collapseSidebar")}
            aria-controls="work-sidebar"
            aria-expanded={true}
            tooltip={t("appShell.collapseSidebar")}
            icon={<Icon name="sidebar" />}
            onClick={() => toggleSidebar(true)}
          />
        )
      }
    />
  );
  const notices = (
    <div className="shell-notices">
      <ConnectionStatus reconnecting={reconnecting} />
      <Notices
        notices={capabilities.notices ?? []}
        openExternal={guard.openExternal}
      />
      {isReadOnly(org, workspace) && (
        <aside className="notice">
          {org.suspended
            ? t("appShell.organizationSuspendedWorkspaceDataIsReadOnly")
            : t("appShell.workspaceArchivedDataIsReadOnly")}
        </aside>
      )}
    </div>
  );
  const content = (
    <main className="content" id="workspace-content" tabIndex={-1}>
      <div className="shell-page">
        <WorkBarSlots.Provider value={{ title: barTitle, actions: barActions }}>
          <WorkspaceProjection value={{ people, channels, interruptedAt }}>
            <WorkHistory value={history}>
              <WorkNavigationGuard section={section} guard={guard}>
                {children}
              </WorkNavigationGuard>
            </WorkHistory>
          </WorkspaceProjection>
        </WorkBarSlots.Provider>
      </div>
    </main>
  );
  return (
    <div
      data-titlebar={titlebar}
      className={`shell${collapsed ? " shell--collapsed" : ""}${work ? " shell--work" : ""}`}
    >
      <SkipLink />
      {titlebar === "standalone" && (
        <WindowTitlebar
          locked={guard.locked}
          drawer={drawer}
          onMenu={() => setDrawer(true)}
          desktopToggle={
            <Button
              className="window-sidebar-toggle"
              ref={collapsed ? expandToggle : collapseToggle}
              variant="quiet"
              size="sm"
              aria-label={t(
                collapsed
                  ? "appShell.expandSidebar"
                  : "appShell.collapseSidebar",
              )}
              aria-controls="work-sidebar"
              aria-expanded={!collapsed}
              disabled={guard.locked}
              icon={<Icon name="sidebar" />}
              onClick={() => toggleSidebar(!collapsed)}
            />
          }
        />
      )}
      <aside
        id="work-sidebar"
        className="sidebar ui-sidebar"
        inert={guard.locked}
      >
        {titlebar === "integrated" && (
          <div className="window-rail">
            <DesktopNavigation locked={guard.locked} />
          </div>
        )}
        {menu()}
      </aside>
      <div className="shell-main">
        <TopBar
          section={section}
          workspace={workspace.name}
          title={title}
          organization={tenancy === "multi_organization" ? org.name : undefined}
          onMenu={titlebar === "standalone" ? undefined : () => setDrawer(true)}
          leading={
            collapsed &&
            titlebar === "integrated" && (
              <DesktopNavigation locked={guard.locked} />
            )
          }
          expandToggle={titlebar === "standalone" ? null : expandToggle}
          onExpand={() => toggleSidebar(false)}
          onSearch={search}
          {...(work
            ? { titleSlot: setBarTitle, actionsSlot: setBarActions }
            : {})}
        />
        {notices}
        {content}
      </div>
      <Dialog
        open={drawer && !guard.locked && !guard.confirming}
        close={() => setDrawer(false)}
        title={t("nav.title")}
        kind="navigation"
      >
        <div className="mobile-sidebar">{menu(true)}</div>
      </Dialog>
      <CommandPalette
        open={palette && !guard.locked && !guard.confirming}
        close={() => setPalette(false)}
        commands={commands}
        initialQuery={paletteInitialQuery}
        status={
          quickCards.isError ? (
            <ErrorState
              error={quickCards.error}
              again={() => void quickCards.refetch()}
            />
          ) : quickCards.isPending ? (
            <p className="muted command-empty" role="status">
              {t("common.loading")}
            </p>
          ) : undefined
        }
      />
      <NavigationGuard guard={guard}>
        {tenancy === "multi_organization" && (
          <CreateOrganization
            open={activeCreation === "organization"}
            close={closeCreation}
          />
        )}
        <CreateWorkspace
          open={allowCreate && activeCreation === "workspace"}
          close={closeCreation}
          org={org}
          tenancy={tenancy}
        />
      </NavigationGuard>
    </div>
  );
}
