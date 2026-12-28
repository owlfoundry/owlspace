import { Tooltip } from "../components/ui/Tooltip";
import { useWindowControlsOverlay } from "../platform/window-mode";
import { DesktopNavigation, WindowTitlebar } from "./WindowChrome";
import { TopBarFrame } from "./TopBar";
import { WorkBarSlots } from "./WorkBar";
import { NavigationGuard, useShellGuard } from "./NavigationGuard";
import { useEffect, useRef, useState, type ReactNode } from "react";
import { Link, useLocation, useNavigate } from "react-router";
import { useWorkspaceSocket } from "../api/ws";
import type { Schema } from "../api/session";
import { SettingsPage } from "../components/layout/PageLayout";
import { Button, Dialog, ErrorState, Icon } from "../components/ui";
import { CommandPalette } from "../components/ui/CommandPalette";
import { useAction } from "../components/ui/action";
import { useLocale } from "../i18n/provider";
import { signOut } from "../pages/Auth";
import {
  CreateOrganization,
  CreateWorkspace,
  isOrgAdmin,
} from "../pages/Workspace";
import {
  firstSettings,
  inboxWorkspace,
  organizationSettingsPath,
  personalSettingsPath,
  settingsPath,
  settingsQuery,
  workspacePath,
  settingsWorkspace,
  type SettingsTarget,
  type Tenancy,
  type Org,
  type Workspace,
} from "../routes";
import { commandPaletteShortcut } from "./keyboard";
import { scopeLabels, settingsPageWidth, visibleSettings } from "./settings";
import { SettingsCrossLinks, SettingsNav } from "./SettingsNav";
import { Notices, settingsCommands } from "./AppShell";
import {
  accountSurfaces,
  organizationBadges,
  organizationNavSurfaces,
  paletteSurfaces,
  surfaceLinks,
} from "./extension-surfaces";
import { OrganizationBadgeStrip, SurfaceActions } from "./SurfaceActions";
import { OrganizationPicker, WorkspacePicker } from "./WorkspaceSwitcher";
import { SidebarAccount } from "./Sidebar";
import {
  ConnectionStatus,
  SidebarSearch,
  SkipLink,
  useCloseDrawerOnDesktop,
} from "./ShellControls";

export type SettingsSignOut = {
  run: () => void;
  pending: boolean;
  error: unknown;
};

type CreationIntent = { account: string; routeKey: string } & (
  { scope: "organization" } | { scope: "workspace"; organizationId: string }
);

export function SettingsShell({
  target,
  tenancy,
  session,
  capabilities,
  recent,
  locked: draftLocked,
  dirty: pageDirty,
  children,
}: {
  target: SettingsTarget;
  tenancy: Tenancy;
  session: Schema<"SessionContext">;
  capabilities: Schema<"CapabilitiesResponse">;
  recent: string | null;
  locked: boolean;
  dirty: boolean;
  children: (_signOut: SettingsSignOut) => ReactNode;
}) {
  const { t } = useLocale();
  const where = useLocation();
  const navigate = useNavigate();
  const [drawer, setDrawer] = useState(false);
  const titlebar = useWindowControlsOverlay();
  const [railCollapsed, setRailCollapsed] = useState(false);
  const collapsed = railCollapsed && titlebar === "standalone";
  const railToggle = useRef<HTMLButtonElement>(null);
  const [barTitle, setBarTitle] = useState<HTMLSpanElement | null>(null);
  const [barActions, setBarActions] = useState<HTMLDivElement | null>(null);
  const desktopBack = useRef<HTMLAnchorElement>(null);
  useCloseDrawerOnDesktop(
    drawer,
    setDrawer,
    titlebar === "standalone" ? railToggle : desktopBack,
  );
  const [palette, setPalette] = useState(false);
  const [creation, setCreation] = useState<CreationIntent>();
  useEffect(() => {
    setDrawer(false);
    setCreation(undefined);
  }, [where.key]);
  const [draftVersion, setDraftVersion] = useState(0);
  const logout = useAction();
  const guard = useShellGuard(draftLocked || logout.pending, pageDirty, {
    tenancy,
    organizations: session.organizations,
    account: session.account_id,
    recent,
  });
  const { locked, openExternal } = guard;
  const close = () => setDrawer(false);
  useEffect(() => {
    const keyboard = (event: KeyboardEvent) => {
      if (
        !locked &&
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
        setPalette((value) => !value);
      }
    };
    window.addEventListener("keydown", keyboard);
    return () => window.removeEventListener("keydown", keyboard);
  }, [locked]);

  const { org } = target;
  const account = session.account_id;
  const multiOrg = tenancy === "multi_organization";
  const allowCreateWorkspace = org && isOrgAdmin(org) && !org.suspended;
  function startCreation(scope: "organization" | "workspace") {
    const owner = { account, routeKey: where.key };
    let intent: CreationIntent;
    if (scope === "organization") intent = { ...owner, scope };
    else if (allowCreateWorkspace)
      intent = { ...owner, scope, organizationId: org.organization_id };
    else return;
    guard.run((discarded) => {
      // Clear discarded page drafts before the creation flow navigates to its result.
      if (discarded) setDraftVersion((version) => version + 1);
      close();
      setCreation(intent);
    });
  }
  const createOrg = () => startCreation("organization");
  const createWorkspace = () => startCreation("workspace");
  const activeCreation =
    creation?.account === account &&
    creation.routeKey === where.key &&
    (creation.scope === "organization" ||
      (allowCreateWorkspace && creation.organizationId === org.organization_id))
      ? creation.scope
      : undefined;
  const closeCreation = () => setCreation(undefined);
  const { workspace, returnTo, state } = settingsWorkspace(
    target,
    tenancy,
    recent,
    account,
    where.state,
  );
  const { reconnecting } = useWorkspaceSocket(
    org?.organization_id,
    workspace?.workspace_id,
  );
  const back =
    org && workspace && workspace.lifecycle === "active"
      ? (returnTo ?? workspacePath(tenancy, org, workspace, "boards"))
      : tenancy === "multi_organization" && org
        ? `/organization/${org.organization_id}`
        : "/workspaces";
  const backLabel =
    workspace?.lifecycle === "active"
      ? t("settings.backNamed", { workspace: workspace.name })
      : tenancy === "multi_organization" && org
        ? t("settings.backNamed", { workspace: org.name })
        : t("settings.backWorkspaces");
  const requestSignOut = () => guard.run(() => void logout.run(signOut));
  function open(path: string, nextState = state) {
    if (locked) return;
    close();
    void navigate(path, { state: nextState });
  }
  function switchWorkspace(nextOrg: Org, next: Workspace) {
    const page =
      target.scope === "workspace" &&
      visiblePage("workspace", target.page, nextOrg, next)
        ? target.page
        : firstSettings("workspace", nextOrg, next);
    if (page)
      open(
        settingsPath(tenancy, nextOrg, next, page) +
          settingsQuery(where.search, page, true),
        {
          account,
          organizationId: nextOrg.organization_id,
          returnTo: undefined,
        },
      );
  }
  function switchOrganization(id: string) {
    const next = session.organizations.find(
      ({ organization_id }) => organization_id === id,
    );
    if (!next || next === org) return;
    const nextState = { account, organizationId: id, returnTo: undefined };
    if (target.scope === "workspace") {
      const active = inboxWorkspace([next], recent);
      if (active) switchWorkspace(next, active.workspace);
      else open(`/organization/${id}`, nextState);
    } else if (target.scope === "organization") {
      const page = visiblePage("organization", target.page, next)
        ? target.page
        : firstSettings("organization", next);
      if (page)
        open(
          organizationSettingsPath(tenancy, next, page) +
            settingsQuery(where.search, page, true),
          nextState,
        );
    } else {
      open(
        personalSettingsPath(tenancy, next, target.page) +
          settingsQuery(where.search, target.page, true),
        nextState,
      );
    }
  }
  const links = surfaceLinks(capabilities.surfaces);
  const sidebarLinks =
    target.scope === "organization" ? organizationNavSurfaces(links, org) : [];
  const badges = organizationBadges(
    capabilities.organization_badges,
    session.organizations,
  );
  const scopeLabel = t(scopeLabels[target.scope]);
  const identityOrg =
    target.scope === "personal" && tenancy === "single_organization"
      ? undefined
      : org;
  const activeBadge = identityOrg
    ? badges.get(identityOrg.organization_id)
    : undefined;
  const switchers = (
    <div className="settings-identity">
      <span className="settings-scope">{scopeLabel}</span>
      {identityOrg && (
        <div className="workspace-switchers">
          {multiOrg ? (
            <OrganizationPicker
              org={identityOrg}
              organizations={session.organizations}
              badges={badges}
              prominent={target.scope !== "workspace"}
              onSwitch={switchOrganization}
              onCreate={createOrg}
            />
          ) : (
            target.scope !== "workspace" && (
              <Tooltip text={identityOrg.name}>
                <bdi className="settings-static-name" tabIndex={0}>
                  {identityOrg.name}
                </bdi>
              </Tooltip>
            )
          )}
          {target.scope === "workspace" && (
            <WorkspacePicker
              org={target.org}
              workspace={target.workspace}
              onSwitch={(next) => switchWorkspace(target.org, next)}
              onCreate={allowCreateWorkspace ? createWorkspace : undefined}
            />
          )}
          <OrganizationBadgeStrip
            badge={activeBadge}
            navigation={sidebarLinks}
            open={openExternal}
            showLabel={tenancy !== "multi_organization"}
          />
        </div>
      )}
    </div>
  );
  const mobileName =
    target.scope === "workspace" ? target.workspace.name : identityOrg?.name;
  const mobileContext =
    target.scope === "workspace" && tenancy === "multi_organization"
      ? identityOrg?.name
      : undefined;
  const menu = (
    <>
      <div className="settings-nav-stack">
        <SettingsNav
          target={target}
          tenancy={tenancy}
          state={state}
          close={close}
        >
          <SurfaceActions
            links={sidebarLinks}
            open={openExternal}
            className="nav-link"
          />
        </SettingsNav>
      </div>
      <SidebarAccount
        session={session}
        accountPath={target.scope === "personal" ? undefined : "/account"}
        state={state}
        close={close}
        signingOut={logout.pending}
        signOutNotice={<ErrorState error={logout.error} />}
        onSignOut={requestSignOut}
        accountActions={
          <SurfaceActions links={accountSurfaces(links)} open={openExternal} />
        }
      >
        <div className="sidebar-footer-links">
          <SettingsCrossLinks
            tenancy={tenancy}
            org={org}
            workspace={workspace}
            exclude={target.scope}
            state={state}
            close={close}
          />
        </div>
      </SidebarAccount>
    </>
  );
  return (
    <NavigationGuard guard={guard}>
      <div
        className={`shell shell--settings${collapsed ? " shell--collapsed" : ""}`}
        data-titlebar={titlebar}
      >
        <SkipLink />
        {titlebar === "standalone" && (
          <WindowTitlebar
            locked={locked}
            drawer={drawer}
            onMenu={() => setDrawer(true)}
            desktopToggle={
              <Button
                className="window-sidebar-toggle"
                ref={railToggle}
                variant="quiet"
                size="sm"
                aria-label={t(
                  collapsed
                    ? "appShell.expandSidebar"
                    : "appShell.collapseSidebar",
                )}
                aria-controls="settings-sidebar"
                aria-expanded={!collapsed}
                disabled={locked}
                icon={<Icon name="sidebar" />}
                onClick={() => setRailCollapsed(!collapsed)}
              />
            }
          />
        )}
        <aside
          id="settings-sidebar"
          className="sidebar ui-sidebar"
          inert={locked}
        >
          {titlebar === "integrated" && (
            <div className="window-rail">
              <DesktopNavigation locked={locked} />
            </div>
          )}
          <div className="settings-rail-actions">
            <Link
              className="nav-link settings-back"
              to={back}
              ref={desktopBack}
              aria-label={backLabel}
            >
              <Icon name="back" />
              <span>{t("settings.backShort")}</span>
            </Link>
            <SidebarSearch onClick={() => setPalette(true)} />
          </div>
          {switchers}
          {menu}
        </aside>
        <div className="shell-main">
          <TopBarFrame
            title={t(
              visibleSettings(target.scope, { org, workspace }).find(
                ([page]) => page === target.page,
              )?.[1] ?? scopeLabels[target.scope],
            )}
            context={
              <>
                {scopeLabel}
                {mobileName && (
                  <>
                    {" "}
                    · <bdi>{mobileName}</bdi>
                  </>
                )}
                {mobileContext && (
                  <>
                    {" "}
                    · <bdi>{mobileContext}</bdi>
                  </>
                )}
              </>
            }
            onMenu={
              titlebar === "standalone" ? undefined : () => setDrawer(true)
            }
            trailing={
              collapsed && (
                <Button
                  className="topbar-search"
                  variant="quiet"
                  size="sm"
                  aria-label={t("nav.searchPages")}
                  aria-haspopup="dialog"
                  icon={<Icon name="search" />}
                  onClick={() => setPalette(true)}
                />
              )
            }
            drawer={drawer}
            titleSlot={setBarTitle}
            actionsSlot={setBarActions}
            inert={locked}
          />
          <div className="shell-notices">
            <ConnectionStatus reconnecting={reconnecting} />
            <Notices
              notices={capabilities.notices ?? []}
              openExternal={openExternal}
            />
            {target.scope === "workspace" &&
              (target.workspace.lifecycle === "archived" || org?.suspended) && (
                <aside className="notice">
                  {t(
                    org?.suspended
                      ? "appShell.organizationSuspendedWorkspaceDataIsReadOnly"
                      : "appShell.workspaceArchivedDataIsReadOnly",
                  )}
                </aside>
              )}
          </div>
          <main
            className="content settings-scroll"
            id="workspace-content"
            tabIndex={-1}
          >
            <SettingsPage
              key={draftVersion}
              width={settingsPageWidth(target.scope, target.page)}
            >
              <WorkBarSlots value={{ title: barTitle, actions: barActions }}>
                {children({
                  run: requestSignOut,
                  pending: logout.pending,
                  error: logout.error,
                })}
              </WorkBarSlots>
            </SettingsPage>
          </main>
        </div>
        <Dialog
          open={drawer && !locked && !guard.confirming}
          close={close}
          title={t(scopeLabels[target.scope])}
          kind="navigation"
        >
          <div className="mobile-sidebar">
            <div className="settings-rail-actions">
              <Link
                className="nav-link settings-back"
                to={back}
                aria-label={backLabel}
                onClick={close}
              >
                <Icon name="back" />
                {t("settings.backShort")}
              </Link>
              <SidebarSearch
                onClick={() => {
                  close();
                  setPalette(true);
                }}
              />
            </div>
            {switchers}
            {menu}
          </div>
        </Dialog>
        <CommandPalette
          open={palette && !locked && !guard.confirming}
          close={() => setPalette(false)}
          commands={[
            ...settingsCommands(t, tenancy, org, workspace, open),
            ...(multiOrg
              ? [
                  {
                    label: t("workspace.createOrganization"),
                    scope: t("settings.organization"),
                    icon: "plus" as const,
                    run: createOrg,
                  },
                ]
              : []),
            ...(allowCreateWorkspace
              ? [
                  {
                    label: t("workspace.createWorkspace"),
                    scope: org.name,
                    icon: "plus" as const,
                    run: createWorkspace,
                  },
                ]
              : []),
            ...paletteSurfaces(links, org, workspace).map(
              ({ label, href, scope }) => ({
                label,
                scope: t(scopeLabels[scope === "account" ? "personal" : scope]),
                run: () => openExternal(href),
              }),
            ),
          ]}
        />
        {multiOrg && (
          <CreateOrganization
            open={activeCreation === "organization"}
            close={closeCreation}
          />
        )}
        {org && allowCreateWorkspace && (
          <CreateWorkspace
            open={activeCreation === "workspace"}
            close={closeCreation}
            org={org}
            tenancy={tenancy}
          />
        )}
      </div>
    </NavigationGuard>
  );
}

function visiblePage<S extends SettingsTarget["scope"]>(
  scope: S,
  page: string,
  org: Org,
  workspace?: Workspace,
) {
  return visibleSettings(scope, { org, workspace }).some(
    ([name]) => name === page,
  );
}
