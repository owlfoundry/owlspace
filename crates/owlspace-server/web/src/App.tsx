import { useLocale } from "./i18n/provider";
import {
  lazy,
  Suspense,
  useEffect,
  useEffectEvent,
  useRef,
  useState,
} from "react";
import { Link, Navigate, Route, Routes, useLocation } from "react-router";
import { readOwlAuthConfig } from "./api/owlauth-config-cache";
import {
  basePath,
  useCapabilities,
  useSession,
  useIdentityEpoch,
  type Schema,
} from "./api/session";
import { useStandaloneForegroundRecovery } from "./api/ws";
import { Button, EmptyState, ErrorState, Skeleton } from "./components/ui";
import { useAction } from "./components/ui/action";
import {
  AuthFrame,
  Invite,
  Login,
  PasswordGate,
  ResetPassword,
  ResetComplete,
  Setup,
  Signup,
  signOut,
} from "./pages/Auth";
import { forgetConnectorReturn } from "./pages/connectors/OAuthNotice";
import {
  CreateOrganization,
  OrganizationCreationForm,
} from "./pages/Workspace";
import {
  agentsRedirect,
  defaultWorkspace,
  firstSettings,
  inboxWorkspace,
  organizationSettingsPath,
  recentWorkspaceKey,
  readRecentWorkspace,
  resolveSettings,
  settingsEntry,
  rememberedReturn,
  rememberReturn,
  resolveWorkspace,
  safeReturn,
  surfaceOpenId,
  workspacePath,
  type Org,
} from "./routes";
import { AppShell } from "./shell/AppShell";
import { AppShellSkeleton, isShellStartupPath } from "./shell/AppShellSkeleton";
import { useShellGuard } from "./shell/NavigationGuard";
import {
  accountSurfaces,
  organizationBadges,
  organizationNavSurfaces,
  resolveSurfaceOpen,
  surfaceLinks,
} from "./shell/extension-surfaces";
import { OrganizationBadgeStrip, SurfaceActions } from "./shell/SurfaceActions";
import { ListPage } from "./components/layout/PageLayout";

const Boards = lazy(() =>
  import("./pages/Boards").then(({ Boards }) => ({ default: Boards })),
);

const Discussions = lazy(() =>
  import("./pages/Discussions").then(({ Discussions }) => ({
    default: Discussions,
  })),
);

const Files = lazy(() =>
  import("./pages/Files").then(({ Files }) => ({ default: Files })),
);

const Agents = lazy(() =>
  import("./pages/Fleet").then(({ AgentsPage }) => ({ default: AgentsPage })),
);

const Inbox = lazy(() =>
  import("./pages/Inbox").then(({ Inbox }) => ({ default: Inbox })),
);

const SettingsExperience = lazy(() =>
  import("./pages/SettingsExperience").then(({ SettingsExperience }) => ({
    default: SettingsExperience,
  })),
);

const OAuthConsent = lazy(() =>
  import("./pages/OAuthConsent").then(({ OAuthConsent }) => ({
    default: OAuthConsent,
  })),
);

function DefaultLanding({ fallback }: { fallback: string }) {
  const { state } = useLocation();
  const [target] = useState(() =>
    state?.surfaceUnavailable ? fallback : (rememberedReturn() ?? fallback),
  );
  useEffect(() => rememberReturn(null), []);
  return <Navigate to={target} state={state} replace />;
}

function OpenSurface({ target }: { target: string | null }) {
  const { t } = useLocale();
  const { openExternal } = useShellGuard(false);
  const opened = useRef(false);
  const follow = useEffectEvent((href: string) => openExternal(href, true));
  useEffect(() => {
    if (!target || opened.current) return;
    opened.current = true;
    rememberReturn(null);
    follow(target);
  }, [target]);
  return target ? (
    <Startup title={t("app.openingExtension")} quiet={false} />
  ) : (
    <Navigate to="/" state={{ surfaceUnavailable: true }} replace />
  );
}

function EntrySurfaces({
  capabilities,
  organizations,
  org,
}: {
  capabilities: Schema<"CapabilitiesResponse">;
  organizations: readonly Org[];
  org?: Org | undefined;
}) {
  const guard = useShellGuard(false);
  const links = surfaceLinks(capabilities.surfaces);
  const navigation = [
    ...organizationNavSurfaces(links, org),
    ...accountSurfaces(links),
  ];
  const badge = org
    ? organizationBadges(capabilities.organization_badges, organizations).get(
        org.organization_id,
      )
    : undefined;
  return (
    <>
      <OrganizationBadgeStrip
        badge={badge}
        navigation={navigation}
        open={guard.openExternal}
      />
      <SurfaceActions links={navigation} open={guard.openExternal} />
    </>
  );
}

function AvailableWorkspaces({
  session,
  capabilities,
}: {
  session: Schema<"SessionContext">;
  capabilities: Schema<"CapabilitiesResponse">;
}) {
  const where = useLocation();
  const { pathname, search } = where;
  const { t } = useLocale();
  const logout = useAction();
  const tenancy = capabilities.tenancy_mode;
  const scopedOrg =
    tenancy === "multi_organization"
      ? session.organizations.find(
          ({ organization_id }) =>
            pathname === `/organization/${organization_id}`,
        )
      : undefined;
  const organizations = scopedOrg ? [scopedOrg] : session.organizations;
  const [createOrganization, setCreateOrganization] = useState(false);
  const [openingFirstOrganization, setOpeningFirstOrganization] =
    useState(false);
  const recent = readRecentWorkspace(session.account_id);
  const settings = resolveSettings(
    pathname,
    search,
    tenancy,
    session.organizations,
    recent,
    settingsEntry(
      tenancy,
      session.organizations,
      session.account_id,
      where.state,
    ).org,
  );
  const scope = resolveWorkspace(pathname, tenancy, session.organizations);
  const redirectAgents = scope && agentsRedirect(where, tenancy, scope);
  const activeWorkspaceId =
    scope?.workspace.lifecycle === "active" && !settings?.redirect
      ? scope.workspace.workspace_id
      : undefined;
  const inboxKey = recentWorkspaceKey(session.account_id);
  useEffect(() => {
    if (!activeWorkspaceId) return;
    try {
      sessionStorage.setItem(inboxKey, activeWorkspaceId);
    } catch {
      /* Workspace fallback works with storage disabled. */
    }
  }, [activeWorkspaceId, inboxKey]);
  if (pathname === "/inbox") {
    const inbox = inboxWorkspace(organizations, recent);
    if (inbox)
      return (
        <Navigate
          replace
          to={
            workspacePath(tenancy, inbox.org, inbox.workspace, "inbox") + search
          }
        />
      );
  }
  if (pathname === "/") {
    const fallback =
      defaultWorkspace(organizations) ?? inboxWorkspace(organizations);
    return (
      <DefaultLanding
        fallback={
          fallback
            ? workspacePath(tenancy, fallback.org, fallback.workspace, "boards")
            : "/workspaces"
        }
      />
    );
  }
  if (redirectAgents) return <Navigate replace to={redirectAgents} />;
  if (settings)
    return (
      <Suspense
        fallback={
          <AppShellSkeleton
            pathname={pathname}
            search={search}
            label={t("common.loading")}
          />
        }
      >
        <SettingsExperience
          resolution={settings}
          session={session}
          capabilities={capabilities}
          recent={recent}
        />
      </Suspense>
    );
  if (scope && scope.section !== "settings" && scope.section !== "for-agents") {
    const props = { org: scope.org, workspace: scope.workspace, tenancy };
    if (pathname === workspacePath(tenancy, scope.org, scope.workspace))
      return (
        <Navigate
          replace
          to={workspacePath(tenancy, scope.org, scope.workspace, "boards")}
        />
      );
    return (
      <AppShell
        {...props}
        section={scope.section}
        reference={scope.reference}
        session={session}
        capabilities={capabilities}
      >
        <div
          id="workspace-scroll"
          key={`${scope.org.organization_id}:${scope.workspace.workspace_id}:${scope.section === "cards" ? "boards" : scope.section}`}
        >
          <Suspense
            fallback={
              scope.section === "agents" ? (
                <ListPage aria-busy="true">
                  <Skeleton label={t("fleet.loadingAgents")} />
                </ListPage>
              ) : (
                <Skeleton
                  label={
                    scope.section === "cards"
                      ? t("app.loadingCards")
                      : t("app.loadingWorkspace")
                  }
                />
              )
            }
          >
            {(scope.section === "boards" || scope.section === "cards") && (
              <Boards
                props={props}
                section={scope.section}
                reference={scope.reference}
                account={session.account_id}
              />
            )}
            {scope.section === "inbox" && (
              <Inbox
                {...props}
                account={session.account_id}
                vapid={capabilities.web_push_vapid_public_key}
              />
            )}
            {(scope.section === "channels" || scope.section === "dms") && (
              <Discussions
                {...props}
                direct={scope.section === "dms"}
                reference={scope.reference}
                account={session.account_id}
              />
            )}
            {scope.section === "agents" && (
              <Agents {...props} account={session.account_id} />
            )}
            {scope.section === "files" && (
              <Files {...props} account={session.account_id} />
            )}
          </Suspense>
        </div>
      </AppShell>
    );
  }
  const empty = session.organizations.length === 0;
  const creatingFirstOrganization =
    tenancy === "multi_organization" && (empty || openingFirstOrganization);
  const visibleWorkspaces = organizations.flatMap((org) =>
    org.workspaces
      .filter(({ lifecycle }) => lifecycle !== "deleted")
      .map((ws) => ({ org, ws })),
  );
  const scopedOrgState = scopedOrg
    ? {
        account: session.account_id,
        organizationId: scopedOrg.organization_id,
      }
    : undefined;
  const scopedOrgSettingsPage = scopedOrg
    ? firstSettings("organization", scopedOrg)
    : undefined;
  return (
    <AuthFrame
      kicker={scopedOrg ? t("app.organization") : t("cloud.access")}
      title={
        creatingFirstOrganization
          ? t("app.welcomeToOwlSpace")
          : empty
            ? t("app.youReSignedIn")
            : scopedOrg
              ? scopedOrg.name
              : t("app.openAWorkspace")
      }
      detail={t("app.signedInAs", {
        account: session.email ?? session.display_name,
      })}
    >
      {creatingFirstOrganization ? (
        <>
          <OrganizationCreationForm
            onCommitted={() => setOpeningFirstOrganization(true)}
            onOpened={() => setOpeningFirstOrganization(false)}
            initialName={
              session.display_name.trim() || t("app.defaultOrganizationName")
            }
          />
          <p className="entry-foot">{t("app.openTeamInvitation")}</p>
        </>
      ) : empty ? (
        <>
          <EmptyState
            variant="section"
            title={t("app.noOrganizationAccessYet")}
            detail={t("app.askAnOrganizationOwnerForAnInvitation")}
          />
          <code className="command-hint">
            owlspace-server admin grant-owner --help
          </code>
        </>
      ) : (
        <>
          <p className="muted">
            {scopedOrg && visibleWorkspaces.length === 0
              ? t("app.noReadableWorkspacesInOrganization", {
                  name: scopedOrg.name,
                })
              : pathname === "/workspaces" || scopedOrg
                ? t("app.noAccessibleDefaultWorkspaceWasFoundChoose")
                : t("app.thisLinkDoesNotPointToA")}
          </p>
          {visibleWorkspaces.map(({ org, ws }) => (
            <Link
              className="button"
              key={ws.workspace_id}
              to={workspacePath(tenancy, org, ws)}
            >
              {org.name} / {ws.name}
            </Link>
          ))}
          {scopedOrg && scopedOrgSettingsPage && (
            <Link
              className="button"
              to={organizationSettingsPath(
                tenancy,
                scopedOrg,
                scopedOrgSettingsPage,
              )}
              state={scopedOrgState}
            >
              {t("settings.organization")}
            </Link>
          )}
          {scopedOrg && (
            <Link to="/workspaces">{t("app.allAccessibleWorkspaces")}</Link>
          )}
        </>
      )}
      {!creatingFirstOrganization && tenancy === "multi_organization" && (
        <>
          <Button variant="primary" onClick={() => setCreateOrganization(true)}>
            {t("workspace.createOrganization")}
          </Button>
          <CreateOrganization
            open={createOrganization}
            close={() => setCreateOrganization(false)}
          />
        </>
      )}
      <EntrySurfaces
        capabilities={capabilities}
        organizations={session.organizations}
        org={scopedOrg}
      />
      <Link to="/account" state={scopedOrgState}>
        {t("app.accountAmpTheme")}
      </Link>
      <ErrorState error={logout.error} />
      <Button
        disabled={logout.pending}
        onClick={() => void logout.run(signOut)}
      >
        {t("nav.signOut")}
      </Button>
    </AuthFrame>
  );
}

function Startup({ title, quiet }: { title: string; quiet: boolean }) {
  const [inGrace, setInGrace] = useState(quiet);
  useEffect(() => {
    if (!inGrace) return;
    if (!quiet) {
      setInGrace(false);
      return;
    }
    const timer = setTimeout(() => setInGrace(false), 250);
    return () => clearTimeout(timer);
  }, [inGrace, quiet]);
  return quiet && inGrace ? (
    <p className="sr-only" role="status">
      {title}
    </p>
  ) : (
    <AuthFrame title={title}>
      <Skeleton />
    </AuthFrame>
  );
}

function Experience() {
  const { t } = useLocale();
  const session = useSession();
  const authenticated =
    session.data === undefined ? undefined : session.data !== null;
  const capabilities = useCapabilities(authenticated);
  useStandaloneForegroundRecovery();
  const where = useLocation();
  const signedOutCallback =
    session.data === null &&
    where.pathname === "/account" &&
    new URLSearchParams(where.search).has("oauth");
  useEffect(() => {
    if (signedOutCallback) forgetConnectorReturn();
  }, [signedOutCallback]);
  if (
    (session.isError && session.data === undefined) ||
    (capabilities.isError && !capabilities.data)
  )
    return (
      <AuthFrame
        title={t("app.connectionInterrupted")}
        detail={t("app.owlspaceCouldnTVerifyYourSessionOr")}
      >
        <ErrorState
          error={
            session.data === undefined ? session.error : capabilities.error
          }
          again={() => {
            if (session.data === undefined) void session.refetch();
            else void capabilities.refetch();
          }}
        />
      </AuthFrame>
    );
  if (session.isPending || capabilities.isPending) {
    const knownAccount =
      !!session.data ||
      document.cookie
        .split(";")
        .some((entry) => entry.trim() === "owlspace_logged_in=1");
    const title = t(
      knownAccount ? "app.checkingYourSession" : "app.openingOwlspace",
    );
    if (
      knownAccount &&
      session.fetchStatus !== "paused" &&
      capabilities.fetchStatus !== "paused" &&
      isShellStartupPath(where.pathname)
    ) {
      return (
        <AppShellSkeleton
          pathname={where.pathname}
          search={where.search}
          label={title}
        />
      );
    }
    // Avoid flashing the startup card on return to a warm login. The session
    // and capabilities still decide whether the login can be shown.
    const quiet =
      !knownAccount &&
      (where.pathname === "/" || where.pathname === "/login") &&
      session.fetchStatus !== "paused" &&
      capabilities.fetchStatus !== "paused" &&
      readOwlAuthConfig() !== undefined;
    return <Startup title={title} quiet={quiet} />;
  }
  if (
    session.data?.must_change_password &&
    !where.pathname.startsWith("/reset-password")
  )
    return <PasswordGate />;
  const path = `${where.pathname}${where.search}${where.hash}`;
  // The router represents a bare `?` or `#` as an empty search or hash.
  const openId =
    where.pathname.startsWith("/open/") && !/[?#]/.test(window.location.href)
      ? surfaceOpenId(path)
      : null;
  const protectedApp = session.data ? (
    <AvailableWorkspaces
      session={session.data}
      capabilities={capabilities.data}
    />
  ) : (
    <Navigate
      replace
      to="/login"
      state={{
        returnTo: signedOutCallback
          ? "/account"
          : where.pathname.startsWith("/open/") && !openId
            ? null
            : safeReturn(path),
      }}
    />
  );
  return (
    <>
      {session.data &&
        where.pathname !== "/" &&
        where.state?.surfaceUnavailable === true && (
          <p className="toast toast--visible" role="status">
            {t("app.extensionUnavailable")}
          </p>
        )}
      <Routes>
        <Route
          path="/setup"
          element={session.data ? <Navigate to="/" replace /> : <Setup />}
        />
        <Route
          path="/login"
          element={
            session.data ? (
              <Navigate to={safeReturn(where.state?.returnTo) ?? "/"} replace />
            ) : (
              <Login capabilities={capabilities.data} />
            )
          }
        />
        <Route
          path="/signup"
          element={
            session.data ? (
              <Navigate to="/" replace />
            ) : (
              <Signup enabled={capabilities.data.auth_local_signup} />
            )
          }
        />
        <Route
          path="/invite/:token"
          element={<Invite session={session.data} />}
        />
        <Route
          path="/oauth/consent"
          element={
            <Suspense
              fallback={<Startup title={t("common.loading")} quiet={false} />}
            >
              <OAuthConsent
                key={where.search}
                session={session.data}
                capabilities={capabilities.data}
              />
            </Suspense>
          }
        />
        <Route path="/reset-password/:token" element={<ResetPassword />} />
        <Route path="/reset-password" element={<ResetComplete />} />
        <Route
          path="/open/*"
          element={
            session.data ? (
              <OpenSurface
                key={where.key}
                target={
                  openId
                    ? resolveSurfaceOpen(
                        openId,
                        capabilities.isError ? [] : capabilities.data.surfaces,
                        session.data.organizations,
                        basePath,
                      )
                    : null
                }
              />
            ) : (
              protectedApp
            )
          }
        />
        <Route path="*" element={protectedApp} />
      </Routes>
    </>
  );
}

export function App() {
  const identityEpoch = useIdentityEpoch();
  return <Experience key={identityEpoch} />;
}
