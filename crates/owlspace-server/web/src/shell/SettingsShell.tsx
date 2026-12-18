import {
  NavigationDraftContext,
  NavigationLockContext,
} from "../components/ui/navigation-lock";
import {
  useCallback,
  useEffect,
  useRef,
  useState,
  type ReactNode,
} from "react";
import {
  Link,
  useBlocker,
  useLocation,
  useNavigate,
  type BlockerFunction,
} from "react-router";
import { useWorkspaceSocket } from "../api/ws";
import type { Schema } from "../api/session";
import { SettingsPage } from "../components/layout/PageLayout";
import {
  Button,
  Combobox,
  Dialog,
  ErrorState,
  Icon,
  WorkspaceMark,
} from "../components/ui";
import { CommandPalette } from "../components/ui/CommandPalette";
import { ConfirmAction } from "../components/ui/Operations";
import { useAction } from "../components/ui/action";
import { useLocale } from "../i18n/provider";
import { signOut } from "../pages/Auth";
import {
  blockAgentContextNavigation,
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
import { scopeLabels, visibleSettings } from "./settings";
import { SettingsCrossLinks, SettingsNav } from "./SettingsNav";
import { Notices, settingsCommands, sameOriginPath } from "./AppShell";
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
  const desktopBack = useRef<HTMLAnchorElement>(null);
  useCloseDrawerOnDesktop(drawer, setDrawer, desktopBack);
  const [palette, setPalette] = useState(false);
  const [leave, setLeave] = useState<(() => void) | null>(null);
  const [modalLocks, setModalLocks] = useState(0);
  const acquireModalLock = useCallback(() => {
    setModalLocks((count) => count + 1);
    return () => setModalLocks((count) => count - 1);
  }, []);
  const [drafts, setDrafts] = useState<{ queryKey: string | undefined }[]>([]);
  const acquireDraft = useCallback((queryKey?: string) => {
    const draft = { queryKey };
    setDrafts((current) => [...current, draft]);
    return () =>
      setDrafts((current) => current.filter((entry) => entry !== draft));
  }, []);
  const dirty = pageDirty || drafts.length > 0;
  const logout = useAction();
  const locked = draftLocked || modalLocks > 0 || logout.pending;
  const approvedUnload = useRef(false);
  const close = () => setDrawer(false);
  const shouldBlock = useCallback<BlockerFunction>(
    (attempt) =>
      blockAgentContextNavigation(
        attempt,
        locked,
        pageDirty,
        drafts.map(({ queryKey }) => queryKey),
      ),
    [locked, pageDirty, drafts],
  );
  const blocker = useBlocker(shouldBlock);
  useEffect(() => {
    if (locked && blocker.state === "blocked") blocker.reset();
  }, [blocker, locked]);
  useEffect(() => {
    if (!locked && !dirty) return;
    const prevent = (event: BeforeUnloadEvent) => {
      if (!approvedUnload.current) event.preventDefault();
    };
    window.addEventListener("beforeunload", prevent);
    return () => window.removeEventListener("beforeunload", prevent);
  }, [locked, dirty]);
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
  const { workspace, returnTo, state } = settingsWorkspace(
    target,
    tenancy,
    recent,
    account,
    where.state,
  );
  const reconnecting = useWorkspaceSocket(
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
  const leaveSettings = (action: () => void) => {
    if (locked) return;
    if (dirty) setLeave(() => action);
    else action();
  };
  const requestSignOut = () => leaveSettings(() => void logout.run(signOut));
  function openExternal(path: string) {
    leaveSettings(() => {
      approvedUnload.current = true;
      try {
        location.assign(path);
      } catch (error) {
        approvedUnload.current = false;
        throw error;
      }
    });
  }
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
  const scopeLabel = t(scopeLabels[target.scope]);
  const identityOrg =
    target.scope === "personal" && target.page === "profile" ? undefined : org;
  const switchers = (
    <div className="settings-identity">
      <span className="settings-scope">{scopeLabel}</span>
      {identityOrg && (
        <div className="workspace-switchers">
          {target.scope === "workspace" && (
            <Combobox
              aria-label={t("nav.switchWorkspace")}
              className="workspace-switcher"
              value={target.workspace.workspace_id}
              options={target.org.workspaces
                .filter((item) => item.lifecycle !== "deleted")
                .map((item) => ({
                  value: item.workspace_id,
                  label: item.name,
                  icon: <WorkspaceMark name={item.name} />,
                  description:
                    item.lifecycle !== "active"
                      ? t("workspace.archivedReadOnly")
                      : undefined,
                }))}
              onValueChange={(id) => {
                const next = target.org.workspaces.find(
                  ({ workspace_id }) => workspace_id === id,
                );
                if (next && next !== target.workspace)
                  switchWorkspace(target.org, next);
              }}
            />
          )}
          {tenancy === "multi_organization" ? (
            <Combobox
              aria-label={t("nav.switchOrganization")}
              className={
                target.scope === "workspace"
                  ? "organization-switcher"
                  : "workspace-switcher"
              }
              value={identityOrg.organization_id}
              options={session.organizations.map((entry) => ({
                value: entry.organization_id,
                label: entry.name,
              }))}
              onValueChange={switchOrganization}
            />
          ) : target.scope !== "workspace" ? (
            <bdi className="settings-static-name" title={identityOrg.name}>
              {identityOrg.name}
            </bdi>
          ) : null}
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
        />
      </div>
      <SidebarAccount
        session={session}
        accountPath={target.scope === "personal" ? undefined : "/account"}
        state={state}
        close={close}
        signingOut={logout.pending}
        signOutNotice={<ErrorState error={logout.error} />}
        onSignOut={requestSignOut}
      >
        <SettingsCrossLinks
          tenancy={tenancy}
          org={org}
          workspace={workspace}
          exclude={target.scope}
          state={state}
          close={close}
        />
      </SidebarAccount>
    </>
  );
  return (
    <div className="shell shell--settings">
      <SkipLink />
      <aside className="sidebar ui-sidebar" inert={locked}>
        <div className="settings-rail-actions">
          <Link
            className="nav-link settings-back"
            to={back}
            ref={desktopBack}
            aria-label={backLabel}
            title={backLabel}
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
        <header className="settings-mobile-header ui-topbar" inert={locked}>
          <Link
            className="nav-link settings-back"
            to={back}
            aria-label={backLabel}
            title={backLabel}
          >
            <Icon name="back" />
          </Link>
          <Button
            variant="quiet"
            className="settings-drawer-trigger"
            aria-haspopup="dialog"
            aria-expanded={drawer}
            title={[scopeLabel, mobileName, mobileContext]
              .filter(Boolean)
              .join(" · ")}
            onClick={() => setDrawer(true)}
          >
            <span className="settings-mobile-label">
              {mobileName ? (
                <>
                  <small>{scopeLabel}</small>
                  <strong>
                    <bdi>{mobileName}</bdi>
                    {mobileContext && (
                      <>
                        {" "}
                        · <bdi>{mobileContext}</bdi>
                      </>
                    )}
                  </strong>
                </>
              ) : (
                <strong>{scopeLabel}</strong>
              )}
            </span>
            <Icon name="chevron" />
          </Button>
          <Button
            variant="quiet"
            size="sm"
            className="settings-mobile-search"
            aria-label={t("nav.searchPages")}
            aria-haspopup="dialog"
            title={t("nav.openPalette")}
            icon={<Icon name="search" />}
            onClick={() => setPalette(true)}
          />
        </header>
        <div className="settings-scroll">
          <main className="content" id="workspace-content" tabIndex={-1}>
            <div className="shell-notices">
              <ConnectionStatus reconnecting={reconnecting} />
              <Notices
                notices={capabilities.notices ?? []}
                openExternal={openExternal}
              />
            </div>
            <SettingsPage>
              <NavigationLockContext value={acquireModalLock}>
                <NavigationDraftContext value={acquireDraft}>
                  {children({
                    run: requestSignOut,
                    pending: logout.pending,
                    error: logout.error,
                  })}
                </NavigationDraftContext>
              </NavigationLockContext>
            </SettingsPage>
          </main>
        </div>
      </div>
      <Dialog
        open={drawer && !locked && blocker.state !== "blocked" && !leave}
        close={close}
        title={t(scopeLabels[target.scope])}
        kind="navigation"
      >
        <div className="mobile-sidebar">
          {switchers}
          {menu}
        </div>
      </Dialog>
      <CommandPalette
        open={palette && !locked && blocker.state !== "blocked" && !leave}
        close={() => setPalette(false)}
        commands={[
          ...settingsCommands(t, tenancy, org, workspace, open),
          ...capabilities.surfaces.flatMap(({ label, href, scope }) => {
            const path = sameOriginPath(href);
            return path
              ? [{ label, scope, run: () => openExternal(path) }]
              : [];
          }),
        ]}
      />
      {!locked && blocker.state === "blocked" && (
        <Dialog open title={t("context.discard")} close={blocker.reset}>
          <p>{t("context.leaveDetail")}</p>
          <div className="row operation-actions">
            <Button onClick={blocker.reset}>{t("common.cancel")}</Button>
            <Button variant="danger" onClick={blocker.proceed}>
              {t("context.discard")}
            </Button>
          </div>
        </Dialog>
      )}
      {!locked && blocker.state !== "blocked" && leave && (
        <ConfirmAction
          title={t("context.discard")}
          detail={t("context.leaveDetail")}
          label={t("context.discard")}
          close={() => setLeave(null)}
          perform={async () => leave()}
        />
      )}
    </div>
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
