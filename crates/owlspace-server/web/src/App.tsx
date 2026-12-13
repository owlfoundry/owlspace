import { lazy, Suspense, useEffect, useState } from "react";
import { Link, Navigate, Route, Routes, useLocation } from "react-router";
import {
  useCapabilities,
  useSession,
  useSessionEpoch,
  type Schema,
} from "./api/session";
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
import { AccountTabs, Credentials } from "./pages/Credentials";
import { Fleet } from "./pages/Fleet";
import { OAuthConsent } from "./pages/OAuthConsent";
import { Members } from "./pages/Members";
import { Account, Overview, WorkspaceSettings } from "./pages/Workspace";
import {
  defaultWorkspace,
  rememberedReturn,
  rememberReturn,
  resolveWorkspace,
  safeReturn,
  workspacePath,
} from "./routes";
import { AppShell } from "./shell/AppShell";
import { navigation } from "./shell/navigation";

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
  const { pathname } = useLocation();
  const logout = useAction();
  const tenancy = capabilities.tenancy_mode;
  const scopedOrg = pathname.startsWith("/organization/")
    ? session.organizations.find(
        ({ organization_id }) =>
          pathname === `/organization/${organization_id}`,
      )
    : undefined;
  const organizations = scopedOrg ? [scopedOrg] : session.organizations;
  const defaultScope = defaultWorkspace(organizations);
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
  const scope =
    pathname === "/inbox" && defaultScope
      ? { ...defaultScope, section: "inbox" as const, reference: undefined }
      : resolveWorkspace(pathname, tenancy, session.organizations);
  if (scope) {
    const props = { org: scope.org, workspace: scope.workspace, tenancy };
    return (
      <AppShell
        {...props}
        section={scope.section}
        reference={scope.reference}
        session={session}
        capabilities={capabilities}
      >
        <div
          key={`${scope.org.organization_id}:${scope.workspace.workspace_id}:${scope.section === "cards" ? "boards" : scope.section}`}
        >
          <Suspense
            fallback={
              <Skeleton
                label={
                  scope.section === "cards"
                    ? "Loading Cards"
                    : `Loading ${navigation.find(({ section }) => section === scope.section)?.label ?? "Workspace"}`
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
            {scope.section === "automation" && <Automation {...props} />}
            {scope.section === "webhooks" && <Webhooks {...props} />}
            {scope.section === "files" && (
              <Files {...props} account={session.account_id} />
            )}
          </Suspense>
          {scope.section === "overview" && <Overview {...props} />}
          {scope.section === "fleet" && (
            <Fleet {...props} capabilities={capabilities} />
          )}
          {scope.section === "members" && (
            <Members
              {...props}
              session={session}
              local={capabilities.auth_local_password}
            />
          )}
          {scope.section === "settings" && <WorkspaceSettings {...props} />}
          {(scope.section === "account" || scope.section === "credentials") && (
            <>
              <AccountTabs
                profile={workspacePath(
                  tenancy,
                  scope.org,
                  scope.workspace,
                  "account",
                )}
                credentials={workspacePath(
                  tenancy,
                  scope.org,
                  scope.workspace,
                  "credentials",
                )}
              />
              {scope.section === "account" ? (
                <Account
                  session={session}
                  local={capabilities.auth_local_password}
                />
              ) : (
                <Credentials
                  session={session}
                  capabilities={capabilities}
                  initialOrg={scope.org}
                />
              )}
            </>
          )}
        </div>
      </AppShell>
    );
  }
  if (pathname === "/account" || pathname === "/account/credentials")
    return (
      <AuthFrame title="Your preferences">
        <AccountTabs profile="/account" credentials="/account/credentials" />
        {pathname === "/account" ? (
          <Account session={session} local={capabilities.auth_local_password} />
        ) : (
          <Credentials session={session} capabilities={capabilities} />
        )}
      </AuthFrame>
    );
  const empty = session.organizations.length === 0;
  return (
    <AuthFrame
      kicker="Access"
      title={empty ? "You’re signed in" : "Open a Workspace"}
      detail={`Signed in as ${session.email ?? session.display_name}.`}
    >
      {empty ? (
        <>
          <EmptyState
            title="No Organization access yet"
            detail="Ask an Organization owner for an invitation. If you operate this instance, run the owner command on the host."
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
              ? "No accessible default Workspace was found. Choose a Workspace you can access."
              : "This link does not point to a Workspace you can currently access."}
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
          {scopedOrg && <Link to="/">All accessible Workspaces</Link>}
        </>
      )}
      <Link to="/account">Account &amp; theme</Link>
      <ErrorState error={logout.error} />
      <Button
        disabled={logout.pending}
        onClick={() => void logout.run(signOut)}
      >
        Sign out
      </Button>
    </AuthFrame>
  );
}

function Experience() {
  const session = useSession();
  const capabilities = useCapabilities(!!session.data);
  const where = useLocation();
  if (
    (session.isError && session.data === undefined) ||
    (capabilities.isError && !capabilities.data)
  )
    return (
      <AuthFrame
        title="Connection interrupted"
        detail="OwlSpace couldn’t verify your session or deployment settings."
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
            ? "Checking your session"
            : "Opening OwlSpace"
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
      state={{ returnTo: safeReturn(where.pathname) }}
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
  const epoch = useSessionEpoch();
  return <Experience key={epoch} />;
}
