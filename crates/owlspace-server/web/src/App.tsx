import { useQuery } from "@tanstack/react-query";
import { lazy, Suspense, useEffect, useState, type ReactNode } from "react";
import {
  Link,
  Navigate,
  NavLink,
  Route,
  Routes,
  useLocation,
  useNavigate,
} from "react-router";

import {
  appUrl,
  useCapabilities,
  useSession,
  useSessionEpoch,
  type Schema,
} from "./api/session";
import { boardsOptions, cardsOptions } from "./api/boards";
import { readable } from "./api/workspace";
import { useWorkspaceSocket } from "./api/ws";
import { useInboxBadge } from "./api/inbox";
import { CommandPalette, type Command } from "./components/ui/CommandPalette";
import {
  Avatar,
  Button,
  Dialog,
  EmptyState,
  ErrorState,
  Kbd,
  Select,
  Skeleton,
} from "./components/ui/Primitives";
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
import {
  Account,
  CreateWorkspace,
  Overview,
  WorkspaceSettings,
  isOrgAdmin,
  isReadOnly,
  type WorkspaceProps,
} from "./pages/Workspace";
import {
  defaultWorkspace,
  rememberedReturn,
  rememberReturn,
  resolveWorkspace,
  safeReturn,
  workspacePath,
  type Section,
} from "./routes";
import { ThemePicker } from "./theme";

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

const navigation: { section: Section; label: string; icon: string }[] = [
  {
    section: "boards",
    label: "Boards",
    icon: "M3 3h12v12H3z M7 3v12 M11 3v12",
  },
  {
    section: "inbox",
    label: "Inbox",
    icon: "M2.5 10 5 4h8l2.5 6v4H2.5z M3 10h4l1 2h2l1-2h4",
  },
  {
    section: "channels",
    label: "Channels",
    icon: "M7 3 5 15m8-12-2 12M3 7h12M2 11h12",
  },
  {
    section: "dms",
    label: "Direct messages",
    icon: "M3 4h12v8H8l-4 3v-3H3z M6 8h6",
  },
  {
    section: "automation",
    label: "Automation",
    icon: "M10 2 4 10h5l-1 6 6-8H9z",
  },
  {
    section: "webhooks",
    label: "Outbound webhooks",
    icon: "M4 6h7l-3-3m3 3-3 3m6 3H7l3 3m-3-3 3-3",
  },
  {
    section: "files",
    label: "Files",
    icon: "M4 3h6l4 4v8H4z M10 3v4h4 M7 10h4",
  },
  {
    section: "overview",
    label: "Workspace overview",
    icon: "M3 3h12v12H3z M3 8h12 M8 8v7",
  },
  {
    section: "members",
    label: "Members & invites",
    icon: "M2.5 15v-2a3 3 0 0 1 3-3h4a3 3 0 0 1 3 3v2 M5 5.8a2.5 2.5 0 1 0 5 0 2.5 2.5 0 0 0-5 0 M12.5 10.3a3 3 0 0 1 3 3V15 M12.2 3.6a2.4 2.4 0 0 1 0 4.5",
  },
  {
    section: "fleet",
    label: "Fleet",
    icon: "M2.5 3.5h13v7h-13z M6 14.5h6 M9 10.5v4 M5 7h.1 M8 7h.1",
  },
  {
    section: "settings",
    label: "Workspace settings",
    icon: "M3 5h12 M3 9h12 M3 13h12 M6 3.5v3 M12 7.5v3 M7 11.5v3",
  },
  {
    section: "account",
    label: "Account & theme",
    icon: "M3 15v-2a3.5 3.5 0 0 1 3.5-3.5h5A3.5 3.5 0 0 1 15 13v2 M6.5 5.4a2.5 2.5 0 1 0 5 0 2.5 2.5 0 0 0-5 0",
  },
];

function Icon({ path }: { path: string }) {
  return (
    <svg
      width="18"
      height="18"
      viewBox="0 0 18 18"
      fill="none"
      aria-hidden="true"
    >
      <path
        d={path}
        stroke="currentColor"
        strokeWidth="1.35"
        strokeLinecap="round"
        strokeLinejoin="round"
      />
    </svg>
  );
}

function sameOriginPath(href: string | null | undefined) {
  if (!href?.startsWith("/") || href.startsWith("//") || href.includes("\\"))
    return null;
  const url = new URL(href, location.origin);
  return url.origin === location.origin
    ? url.pathname + url.search + url.hash
    : null;
}

function Notices({ notices }: { notices: Schema<"DeploymentNotice">[] }) {
  const [hidden, setHidden] = useState(
    () =>
      new Set(
        notices
          .filter(({ notice_id }) => {
            try {
              return (
                localStorage.getItem(`owlspace.notice.${notice_id}`) ===
                "dismissed"
              );
            } catch {
              return false;
            }
          })
          .map(({ notice_id }) => notice_id),
      ),
  );
  return (
    <>
      {notices
        .filter(({ notice_id }) => !hidden.has(notice_id))
        .map((notice) => {
          const href = sameOriginPath(notice.href);
          return (
            <aside className="notice row spread" key={notice.notice_id}>
              <div>
                {notice.message} {href && <a href={href}>Learn more</a>}
              </div>
              {notice.dismissible && (
                <Button
                  variant="quiet"
                  aria-label="Dismiss notice"
                  onClick={() => {
                    try {
                      localStorage.setItem(
                        `owlspace.notice.${notice.notice_id}`,
                        "dismissed",
                      );
                    } catch {
                      /* Dismiss in the current view. */
                    }
                    setHidden(new Set([...hidden, notice.notice_id]));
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

function Shell({
  org,
  workspace,
  tenancy,
  section,
  capabilities,
  session,
  children,
}: WorkspaceProps & {
  section: Section;
  capabilities: Schema<"CapabilitiesResponse">;
  session: Schema<"SessionContext">;
  children: ReactNode;
}) {
  const navigate = useNavigate();
  const [collapsed, setCollapsed] = useState(false);
  const [drawer, setDrawer] = useState(false);
  const [palette, setPalette] = useState(false);
  const [create, setCreate] = useState(false);
  const scope = { org: org.organization_id, workspace: workspace.workspace_id };
  const reconnecting = useWorkspaceSocket(scope.org, scope.workspace);
  const unread = useInboxBadge(
    scope.org,
    scope.workspace,
    session.account_id,
    !!capabilities.web_push_vapid_public_key,
  );
  const quickBoards = useQuery({ ...boardsOptions(scope), enabled: palette });
  const quickCards = useQuery({ ...cardsOptions(scope), enabled: palette });
  const logout = useAction();
  const multi = tenancy === "multi_organization";
  const allowCreate = isOrgAdmin(org) && !org.suspended;
  const surfaceLinks = capabilities.surfaces.flatMap((surface) => {
    const href = sameOriginPath(surface.href);
    return href ? [{ ...surface, href }] : [];
  });
  const open = (path: string) => {
    setDrawer(false);
    navigate(path);
  };
  useEffect(() => {
    const keydown = (event: KeyboardEvent) => {
      if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === "k") {
        event.preventDefault();
        setDrawer(false);
        setPalette((value) => !value);
      }
    };
    window.addEventListener("keydown", keydown);
    return () => window.removeEventListener("keydown", keydown);
  }, []);
  const availableNavigation = navigation.filter(
    ({ section }) =>
      section !== "webhooks" ||
      workspace.effective_role === "admin" ||
      isOrgAdmin(org),
  );
  const commands: Command[] = [
    ...availableNavigation.map(({ section, label }) => ({
      label,
      scope: section === "account" ? "Account" : "Workspace",
      run: () => open(workspacePath(tenancy, org, workspace, section)),
    })),
    {
      label: "Credentials",
      scope: "Account",
      run: () => open(workspacePath(tenancy, org, workspace, "credentials")),
    },
    ...(readable(quickBoards) ?? []).map((board) => ({
      label: board.name,
      scope: "Boards",
      run: () =>
        open(`${workspacePath(tenancy, org, workspace, "boards")}/${board.id}`),
    })),
    ...(readable(quickCards) ?? []).map((card) => ({
      label: `#${card.card_number} ${card.title}`,
      scope: "Cards",
      run: () =>
        open(`${workspacePath(tenancy, org, workspace, "cards")}/${card.id}`),
    })),
    ...org.workspaces
      .filter((ws) => ws.workspace_id !== workspace.workspace_id)
      .map((ws) => ({
        label: ws.name,
        scope: org.name,
        run: () => open(workspacePath(tenancy, org, ws)),
      })),
    ...surfaceLinks.map(({ label, href, scope }) => ({
      label,
      scope,
      run: () => location.assign(href),
    })),
  ];
  const brand = (
    <Link
      className="brand"
      to={workspacePath(tenancy, org, workspace)}
      onClick={() => setDrawer(false)}
      aria-label="OwlSpace home"
    >
      <img src={appUrl("favicon.svg")} alt="" width="28" height="28" />
      <strong>OwlSpace</strong>
    </Link>
  );
  const links = (
    <>
      <button
        className="search-trigger"
        type="button"
        aria-label="Open command palette"
        onClick={() => {
          setDrawer(false);
          setPalette(true);
        }}
      >
        <Icon path="M2.8 7.5a4.7 4.7 0 1 0 9.4 0 4.7 4.7 0 0 0-9.4 0 M11 11l4 4" />
        <span>Go to…</span>
        <Kbd>
          {/Mac|iPhone|iPad/.test(navigator.platform) ? "⌘ K" : "Ctrl K"}
        </Kbd>
      </button>
      <div className="switchers">
        {multi && (
          <label>
            <span>Organization</span>
            <Select
              aria-label="Switch Organization"
              value={org.organization_id}
              onChange={({ target }) => {
                const found = defaultWorkspace(
                  session.organizations.filter(
                    (candidate) => candidate.organization_id === target.value,
                  ),
                );
                if (found)
                  open(workspacePath(tenancy, found.org, found.workspace));
                else open(`/organization/${target.value}`);
              }}
            >
              {session.organizations.map((candidate) => (
                <option
                  key={candidate.organization_id}
                  value={candidate.organization_id}
                >
                  {candidate.name}
                </option>
              ))}
            </Select>
          </label>
        )}
        <label>
          <span>Workspace</span>
          <Select
            aria-label="Switch Workspace"
            value={workspace.workspace_id}
            onChange={({ target }) => {
              const next = org.workspaces.find(
                ({ workspace_id }) => workspace_id === target.value,
              );
              if (next) open(workspacePath(tenancy, org, next));
            }}
          >
            {org.workspaces.map((ws) => (
              <option value={ws.workspace_id} key={ws.workspace_id}>
                {ws.name}
                {ws.lifecycle !== "active" ? " (archived)" : ""}
              </option>
            ))}
          </Select>
        </label>
        {allowCreate && (
          <Button
            variant="quiet"
            className="create-workspace"
            onClick={() => {
              setDrawer(false);
              setCreate(true);
            }}
          >
            + Create Workspace
          </Button>
        )}
      </div>
      <nav aria-label="Workspace navigation">
        {[
          { label: "Work", items: ["boards", "files", "automation"] },
          { label: "Discussions", items: ["channels", "dms"] },
          { label: "Attention", items: ["inbox"] },
          {
            label: "Workspace",
            items: ["overview", "fleet", "members", "settings", "webhooks"],
          },
          { label: "Personal", items: ["account"] },
        ].map(({ label, items }) => (
          <div className="nav-group" key={label}>
            <div className="nav-label">{label}</div>
            {availableNavigation
              .filter((item) => items.includes(item.section))
              .map((item) => (
                <NavLink
                  key={item.section}
                  end={!["boards", "channels", "dms"].includes(item.section)}
                  className="nav-link"
                  data-current-section={
                    (item.section === "account" && section === "credentials") ||
                    (item.section === "boards" && section === "cards") ||
                    (item.section === "inbox" && section === "inbox")
                      ? "true"
                      : undefined
                  }
                  to={workspacePath(tenancy, org, workspace, item.section)}
                  onClick={() => setDrawer(false)}
                  title={item.label}
                >
                  <Icon path={item.icon} />
                  <span>{item.label}</span>
                  {item.section === "inbox" && !!unread && (
                    <bdi
                      className="inbox-nav-count"
                      aria-label={`${unread} unread groups`}
                    >
                      {unread}
                    </bdi>
                  )}
                </NavLink>
              ))}
          </div>
        ))}
        {surfaceLinks.map((surface) => (
          <a
            className="nav-link"
            key={surface.surface_id}
            href={surface.href}
            title={surface.label}
          >
            <Icon path="M5 12l8-8M7 4h6v6 M13 12v3H3V5h3" />
            <span>{surface.label}</span>
          </a>
        ))}
      </nav>
      <div className="sidebar-bottom">
        <div className="theme-row">
          <span>Theme</span>
          <ThemePicker compact />
        </div>
        <div className="profile-row">
          <Avatar name={session.display_name} />
          <p>
            <strong>{session.display_name}</strong>
            <span>{session.email}</span>
          </p>
        </div>
        <ErrorState error={logout.error} />
        <Button
          variant="quiet"
          className="logout"
          aria-label="Sign out"
          disabled={logout.pending}
          onClick={() => void logout.run(signOut)}
        >
          <Icon path="M7 3H3v12h4 M9 9h6l-3-3 m3 3-3 3" />
          <span>Sign out</span>
        </Button>
      </div>
    </>
  );
  return (
    <div className={`shell${collapsed ? " shell--collapsed" : ""}`}>
      <a className="skip-link" href="#workspace-content">
        Skip to content
      </a>
      <aside className="sidebar">
        <div className="sidebar-brand">
          {brand}
          <Button
            variant="quiet"
            className="collapse"
            aria-label={collapsed ? "Expand sidebar" : "Collapse sidebar"}
            onClick={() => setCollapsed(!collapsed)}
          >
            <Icon path="M3 3h12v12H3z M7 3v12" />
          </Button>
        </div>
        {links}
      </aside>
      <div className="shell-main">
        <header className="topbar">
          <Button
            className="mobile-menu"
            variant="quiet"
            aria-label="Open navigation menu"
            onClick={() => setDrawer(true)}
          >
            <Icon path="M3 5h12 M3 9h12 M3 13h12" />
          </Button>
          <span>{workspace.name}</span>
          <span className="topbar-divider">/</span>
          <strong>
            {section === "credentials"
              ? "Credentials"
              : section === "cards"
                ? "Card"
                : navigation.find((item) => item.section === section)?.label}
          </strong>
          {reconnecting && (
            <span className="connection-state" role="status">
              Reconnecting · Showing last loaded data
            </span>
          )}
          <Button
            variant="quiet"
            className="topbar-search"
            aria-label="Search pages"
            onClick={() => setPalette(true)}
          >
            <Icon path="M2.8 7.5a4.7 4.7 0 1 0 9.4 0 4.7 4.7 0 0 0-9.4 0 M11 11l4 4" />
          </Button>
        </header>
        <main className="content" id="workspace-content">
          <Notices
            key={capabilities.notices
              ?.map(({ notice_id }) => notice_id)
              .join(":")}
            notices={capabilities.notices ?? []}
          />
          {isReadOnly(org, workspace) && (
            <aside className="notice">
              {org.suspended
                ? "Organization suspended. Workspace data is read-only."
                : "Workspace archived. Data is read-only."}
            </aside>
          )}
          {children}
        </main>
      </div>
      <Dialog open={drawer} close={() => setDrawer(false)} title="Navigation">
        {links}
      </Dialog>
      <CommandPalette
        open={palette}
        close={() => setPalette(false)}
        commands={commands}
      />
      <CreateWorkspace
        open={create}
        close={() => setCreate(false)}
        org={org}
        tenancy={tenancy}
      />
    </div>
  );
}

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
      <Shell
        {...props}
        section={scope.section}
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
      </Shell>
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
