import { workspaceCapabilities } from "./api/capabilities";
import { useLocale } from "./i18n/provider";
import {
  isSettingPage,
  visibleSettings,
  type SettingPage,
} from "./shell/settings";
import { lazy, Suspense, useEffect, useState } from "react";
import { Link, Navigate, Route, Routes, useLocation } from "react-router";
import {
  useCapabilities,
  useSession,
  useIdentityEpoch,
  type Schema,
} from "./api/session";
import {
  Button,
  EmptyState,
  ErrorState,
  SettingsCard,
  Skeleton,
} from "./components/ui";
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
import { AccountTabs, Credentials } from "./pages/Credentials";
import {
  ConnectorOAuthNotice,
  forgetConnectorReturn,
} from "./pages/connectors/OAuthNotice";
import { OAuthConsent } from "./pages/OAuthConsent";
import { Members, OrganizationMemberships } from "./pages/Members";
import { OrganizationWorkspaces } from "./pages/OrganizationWorkspaces";
import {
  Account,
  CreateOrganization,
  WorkspaceSettings,
} from "./pages/Workspace";
import {
  agentContextPath,
  defaultWorkspace,
  inboxWorkspace,
  settingsPath,
  rememberedReturn,
  rememberReturn,
  resolveWorkspace,
  safeReturn,
  workspacePath,
} from "./routes";
import { SurfaceSkeleton } from "./components/ui/Loading";
import { AppShell } from "./shell/AppShell";

const AgentContext = lazy(() =>
  import("./pages/AgentContext").then(({ AgentContext }) => ({
    default: AgentContext,
  })),
);
const AgentsPage = lazy(() =>
  import("./pages/Fleet").then(({ AgentsPage }) => ({ default: AgentsPage })),
);
const MachinesPage = lazy(() =>
  import("./pages/Machines").then(({ MachinesPage }) => ({
    default: MachinesPage,
  })),
);

const Connectors = lazy(() =>
  import("./pages/Connectors").then(({ Connectors }) => ({
    default: Connectors,
  })),
);

const Boards = lazy(() =>
  import("./pages/Boards").then(({ Boards }) => ({ default: Boards })),
);

const Inbox = lazy(() =>
  import("./pages/Inbox").then(({ Inbox }) => ({ default: Inbox })),
);

const Automation = lazy(() =>
  import("./pages/Automation").then(({ Automation }) => ({
    default: Automation,
  })),
);

const Webhooks = lazy(() =>
  import("./pages/Webhooks").then(({ Webhooks }) => ({ default: Webhooks })),
);

const Discussions = lazy(() =>
  import("./pages/Discussions").then(({ Discussions }) => ({
    default: Discussions,
  })),
);

const Files = lazy(() =>
  import("./pages/Files").then(({ Files }) => ({ default: Files })),
);

function DefaultLanding({ fallback }: { fallback: string }) {
  const [target] = useState(() => rememberedReturn() ?? fallback);
  useEffect(() => rememberReturn(null), []);
  return <Navigate to={target} replace />;
}

function AvailableWorkspaces({
  session,
  capabilities,
}: {
  session: Schema<"SessionContext">;
  capabilities: Schema<"CapabilitiesResponse">;
}) {
  const { pathname, search } = useLocation();
  const [navigationLocked, setNavigationLocked] = useState(false);
  const [contextDirty, setContextDirty] = useState(false);
  const { t } = useLocale();
  const logout = useAction();
  const tenancy = capabilities.tenancy_mode;
  const scopedOrg = pathname.startsWith("/organization/")
    ? session.organizations.find(
        ({ organization_id }) =>
          pathname === `/organization/${organization_id}`,
      )
    : undefined;
  const organizations = scopedOrg ? [scopedOrg] : session.organizations;
  const [createOrganization, setCreateOrganization] = useState(false);
  const defaultScope = defaultWorkspace(organizations);
  const currentScope = resolveWorkspace(
    pathname,
    tenancy,
    session.organizations,
  );
  const activeWorkspaceId =
    currentScope?.workspace.lifecycle === "active"
      ? currentScope.workspace.workspace_id
      : undefined;
  const inboxKey = `owlspace.inbox-workspace.${session.account_id}`;
  useEffect(() => {
    if (!activeWorkspaceId) return;
    try {
      sessionStorage.setItem(inboxKey, activeWorkspaceId);
    } catch {
      /* Workspace fallback works with storage disabled. */
    }
  }, [activeWorkspaceId, inboxKey]);
  if (pathname === "/inbox") {
    let recent: string | null = null;
    try {
      recent = sessionStorage.getItem(inboxKey);
    } catch {
      /* Use the fallback. */
    }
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
  if (defaultScope && (pathname === "/" || scopedOrg)) {
    return (
      <DefaultLanding
        fallback={workspacePath(
          tenancy,
          defaultScope.org,
          defaultScope.workspace,
        )}
      />
    );
  }
  const scope = currentScope;
  if (scope) {
    const props = { org: scope.org, workspace: scope.workspace, tenancy };
    const authority = workspaceCapabilities(scope.org, scope.workspace);
    if (pathname === workspacePath(tenancy, scope.org, scope.workspace))
      return (
        <Navigate
          replace
          to={workspacePath(tenancy, scope.org, scope.workspace, "boards")}
        />
      );
    if (scope.section === "settings" && !scope.reference) {
      const page = authority.workspaceAdmin ? "general" : "account";
      return (
        <Navigate
          replace
          to={settingsPath(tenancy, scope.org, scope.workspace, page) + search}
        />
      );
    }
    const page =
      scope.section === "settings" && isSettingPage(scope.reference ?? "")
        ? (scope.reference as SettingPage)
        : undefined;
    const allowSettings =
      page && visibleSettings(authority).some((item) => item.page === page);
    return (
      <AppShell
        {...props}
        section={scope.section}
        reference={scope.reference}
        navigationLocked={navigationLocked}
        contextDirty={contextDirty}
        session={session}
        capabilities={capabilities}
      >
        <div
          key={`${scope.org.organization_id}:${scope.workspace.workspace_id}:${scope.section === "cards" ? "boards" : scope.section}:${page ?? ""}`}
        >
          <Suspense
            fallback={
              <Skeleton
                label={
                  scope.section === "cards"
                    ? t("app.loadingCards")
                    : t("app.loadingWorkspace")
                }
              />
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
            {scope.section === "for-agents" && (
              <AgentContext
                {...props}
                account={session.account_id}
                onLockChange={setNavigationLocked}
                onDirtyChange={setContextDirty}
              />
            )}
            {scope.section === "files" && (
              <Files {...props} account={session.account_id} />
            )}
          </Suspense>
          {page && !allowSettings && (
            <EmptyState
              title={t("settings.denied")}
              detail={t("settings.deniedDetail")}
            >
              <Link to={settingsPath(tenancy, scope.org, scope.workspace)}>
                {t("settings.account")}
              </Link>
            </EmptyState>
          )}
          {allowSettings && (
            <Suspense fallback={<SurfaceSkeleton kind="settings" />}>
              {page === "automation" && <Automation {...props} />}
              {page === "webhooks" && <Webhooks {...props} />}
              {page === "connectors" && (
                <Connectors {...props} account={session.account_id} />
              )}
              {page === "agents" && (
                <AgentsPage
                  {...props}

                  account={session.account_id}
                />
              )}
              {page === "machines" && (
                <MachinesPage {...props} account={session.account_id} />
              )}
              {page === "members" && <Members {...props} session={session} />}
              {(page === "general" || page === "limits") && (
                <WorkspaceSettings {...props} page={page} />
              )}
              {page === "agent-context" && (
                <AgentContext
                  {...props}
                  account={session.account_id}
                  onLockChange={setNavigationLocked}
                  onDirtyChange={setContextDirty}
                  layer="workspace"
                />
              )}
              {page === "org-agent-context" && (
                <AgentContext
                  {...props}
                  account={session.account_id}
                  onLockChange={setNavigationLocked}
                  onDirtyChange={setContextDirty}
                  layer="organization"
                />
              )}
              {page === "organization" && (
                <WorkspaceSettings {...props} page="organization">
                  <SettingsCard
                    title={t("settings.agentContext")}
                    detail={t("context.organizationSettingsHint")}
                  >
                    <Link
                      to={agentContextPath(
                        tenancy,
                        scope.org,
                        scope.workspace,
                        "organization",
                        "instructions",
                      )}
                    >
                      {t("context.open.organization")} →
                    </Link>
                  </SettingsCard>
                  <OrganizationWorkspaces {...props} />
                  <SettingsCard
                    title={t("settings.machines")}
                    detail={t("runtime.orgMachinesDescription")}
                  >
                    <Link
                      to={`${settingsPath(tenancy, scope.org, scope.workspace, "machines")}${scope.org.workspaces.length > 1 ? "?view=org" : ""}`}
                    >
                      {t("runtime.manageMachines")} →
                    </Link>
                  </SettingsCard>
                  <OrganizationMemberships
                    {...props}
                    session={session}
                    passwordReset={capabilities.auth_local_password}
                  />
                </WorkspaceSettings>
              )}
              {page === "account" && (
                <Account
                  session={session}
                  local={capabilities.auth_local_password}
                />
              )}
              {page === "credentials" && (
                <Credentials
                  session={session}
                  capabilities={capabilities}
                  initialOrg={scope.org}
                />
              )}
            </Suspense>
          )}
        </div>
      </AppShell>
    );
  }
  if (pathname === "/account" || pathname === "/account/credentials")
    return (
      <AuthFrame title={t("app.yourPreferences")}>
        <AccountTabs profile="/account" credentials="/account/credentials" />
        {pathname === "/account" ? (
          <>
            <ConnectorOAuthNotice
              account={session.account_id}
              organizations={session.organizations}
              tenancy={tenancy}
            />
            <Account
              session={session}
              local={capabilities.auth_local_password}
            />
          </>
        ) : (
          <Credentials session={session} capabilities={capabilities} />
        )}
      </AuthFrame>
    );
  const empty = session.organizations.length === 0;
  return (
    <AuthFrame
      kicker={t("cloud.access")}
      title={empty ? t("app.youReSignedIn") : t("app.openAWorkspace")}
      detail={t("app.signedInAs", {
        account: session.email ?? session.display_name,
      })}
    >
      {empty ? (
        <>
          <EmptyState
            title={t("app.noOrganizationAccessYet")}
            detail={t("app.askAnOrganizationOwnerForAnInvitation")}
          />
          {tenancy === "single_organization" && (
            <code className="command-hint">
              owlspace-server admin grant-owner --help
            </code>
          )}
        </>
      ) : (
        <>
          <p className="muted">
            {pathname === "/" || scopedOrg
              ? t("app.noAccessibleDefaultWorkspaceWasFoundChoose")
              : t("app.thisLinkDoesNotPointToA")}
          </p>
          {organizations.flatMap((org) =>
            org.workspaces.map((ws) => (
              <Link
                className="button"
                key={ws.workspace_id}
                to={workspacePath(tenancy, org, ws)}
              >
                {org.name} / {ws.name}
              </Link>
            )),
          )}
          {scopedOrg && <Link to="/">{t("app.allAccessibleWorkspaces")}</Link>}
        </>
      )}
      {tenancy === "multi_organization" && (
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
      <Link to="/account">{t("app.accountAmpTheme")}</Link>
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

function Experience() {
  const { t } = useLocale();
  const session = useSession();
  const capabilities = useCapabilities(!!session.data);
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
          error={session.error ?? capabilities.error}
          again={() => {
            void session.refetch();
            void capabilities.refetch();
          }}
        />
      </AuthFrame>
    );
  if (session.isPending || capabilities.isPending)
    return (
      <AuthFrame
        title={
          document.cookie
            .split(";")
            .some((entry) => entry.trim() === "owlspace_logged_in=1")
            ? t("app.checkingYourSession")
            : t("app.openingOwlspace")
        }
      >
        <Skeleton />
      </AuthFrame>
    );
  if (
    session.data?.must_change_password &&
    !where.pathname.startsWith("/reset-password")
  )
    return <PasswordGate />;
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
          : safeReturn(`${where.pathname}${where.search}${where.hash}`),
      }}
    />
  );
  return (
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
          <OAuthConsent
            key={where.search}
            session={session.data}
            capabilities={capabilities.data}
          />
        }
      />
      <Route path="/reset-password/:token" element={<ResetPassword />} />
      <Route path="/reset-password" element={<ResetComplete />} />
      <Route path="*" element={protectedApp} />
    </Routes>
  );
}

export function App() {
  const identityEpoch = useIdentityEpoch();
  return <Experience key={identityEpoch} />;
}
