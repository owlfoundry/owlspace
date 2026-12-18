import { SettingsPage } from "../components/layout/PageLayout";
import { WorkBarSlots } from "./WorkBar";
import { workspaceCapabilities } from "../api/capabilities";
import { useLocale } from "../i18n/provider";
import { SettingsNav } from "./SettingsNav";
import { visibleSettings } from "./settings";
import { useQuery } from "@tanstack/react-query";
import { useCallback, useEffect, useState, type ReactNode } from "react";
import {
  useBlocker,
  useLocation,
  useNavigate,
  type BlockerFunction,
} from "react-router";
import { type Schema } from "../api/session";
import { boardsOptions, cardsOptions, usePeople } from "../api/boards";
import { channelsOptions, channelPolicyOptions } from "../api/discussions";
import { readable } from "../api/workspace";
import { useWorkspaceSocket } from "../api/ws";
import { useInboxBadge } from "../api/inbox";
import { CommandPalette, type Command } from "../components/ui/CommandPalette";
import { FragmentLink } from "../components/FragmentLink";
import { Button, Dialog, ErrorState } from "../components/ui";
import { ConfirmAction } from "../components/ui/Operations";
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
  blockAgentContextNavigation,
  settingsPath,
  workspacePath,
  type Section,
} from "../routes";
import { Sidebar, SidebarAccount } from "./Sidebar";
import { discussionIdentity } from "../api/discussion-identity";
import { WorkspaceSwitcher } from "./WorkspaceSwitcher";
import { commandPaletteShortcut } from "./keyboard";
import { TopBar, sectionLabels } from "./TopBar";
import { navigation, Icon } from "./navigation";

function sameOriginPath(href: string | null | undefined) {
  if (!href?.startsWith("/") || href.startsWith("//") || href.includes("\\"))
    return null;
  const url = new URL(href, location.origin);
  return url.origin === location.origin
    ? url.pathname + url.search + url.hash
    : null;
}

function Notices({ notices }: { notices: Schema<"DeploymentNotice">[] }) {
  const { t } = useLocale();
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
                {notice.message}{" "}
                {href && (
                  <FragmentLink href={href}>
                    {t("common.learnMore")}
                  </FragmentLink>
                )}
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

export function AppShell({
  org,
  workspace,
  tenancy,
  section,
  reference,
  navigationLocked,
  contextDirty,
  capabilities,
  session,
  children,
}: WorkspaceProps & {
  section: Section;
  navigationLocked: boolean;
  contextDirty: boolean;
  reference: string | undefined;
  capabilities: Schema<"CapabilitiesResponse">;
  session: Schema<"SessionContext">;
  children: ReactNode;
}) {
  const navigate = useNavigate();
  const { t } = useLocale();
  const authority = workspaceCapabilities(org, workspace);
  const settings = section === "settings";
  const work = [
    "boards",
    "cards",
    "channels",
    "dms",
    "files",
    "for-agents",
    "inbox",
  ].includes(section);
  const [barTitle, setBarTitle] = useState<HTMLSpanElement | null>(null);
  const [barActions, setBarActions] = useState<HTMLDivElement | null>(null);
  const where = useLocation();
  const [collapsed, setCollapsed] = useState(false);
  const [drawer, setDrawer] = useState(false);
  const [palette, setPalette] = useState(false);
  const [create, setCreate] = useState(false);
  const [createOrg, setCreateOrg] = useState(false);
  const [confirmSignOut, setConfirmSignOut] = useState(false);
  const shouldBlock = useCallback<BlockerFunction>(
    (attempt) =>
      blockAgentContextNavigation(attempt, navigationLocked, contextDirty),
    [navigationLocked, contextDirty],
  );
  const blocker = useBlocker(shouldBlock);
  useEffect(() => {
    if (navigationLocked && blocker.state === "blocked") blocker.reset();
  }, [blocker, navigationLocked]);
  const blocked =
    !navigationLocked && blocker.state === "blocked" ? blocker : null;
  const scope = { org: org.organization_id, workspace: workspace.workspace_id };
  const reconnecting = useWorkspaceSocket(scope.org, scope.workspace);
  const unread = useInboxBadge(
    scope.org,
    scope.workspace,
    session.account_id,
    !!capabilities.web_push_vapid_public_key,
  );
  const boards = readable(useQuery(boardsOptions(scope))) ?? [];
  const discussions = readable(useQuery(channelsOptions(scope))) ?? [];
  const people = usePeople(scope);
  const readOnly = isReadOnly(org, workspace);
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
  const logout = useAction();
  const allowCreate = authority.organizationWrite;
  const surfaceLinks = capabilities.surfaces.flatMap((surface) => {
    const href = sameOriginPath(surface.href);
    return href ? [{ ...surface, href }] : [];
  });
  const open = (path: string) => {
    setDrawer(false);
    void navigate(path);
  };
  useEffect(() => {
    const keydown = (event: KeyboardEvent) => {
      if (
        !navigationLocked &&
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
    window.addEventListener("keydown", keydown);
    return () => window.removeEventListener("keydown", keydown);
  }, [navigationLocked]);
  const availableNavigation = navigation.filter(({ section }) =>
    [
      "boards",
      "inbox",
      "channels",
      "dms",
      "files",
      "for-agents",
      "settings",
    ].includes(section),
  );
  const commands: Command[] = [
    ...availableNavigation.map(({ section }) => ({
      label: t(sectionLabels[section]),
      scope: t("workspace"),
      run: () =>
        open(
          section === "settings"
            ? settingsPath(tenancy, org, workspace)
            : workspacePath(tenancy, org, workspace, section),
        ),
    })),
    ...visibleSettings(authority).map((item) => ({
      label: t(item.key),
      scope: t(item.group),
      run: () => open(settingsPath(tenancy, org, workspace, item.page)),
    })),
    ...boards.map((board) => ({
      label: board.name,
      scope: t("nav.boards"),
      run: () =>
        open(`${workspacePath(tenancy, org, workspace, "boards")}/${board.id}`),
    })),
    ...(readable(quickCards) ?? []).map((card) => ({
      label: `#${card.card_number} ${card.title}`,
      scope: t("boardSettings.cards"),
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
  const title =
    section === "boards"
      ? !reference &&
        new URLSearchParams(where.search).get("scope") === "workspace"
        ? t("nav.allCards")
        : boards.find((item) => item.id === reference)?.name
      : section === "channels" || section === "dms"
        ? (() => {
            const channel = discussions.find(
              (item) =>
                item.id === reference ||
                (!reference && section === "channels" && item.is_default),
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
    if (navigationLocked) return;
    setDrawer(false);
    setPalette(true);
  };
  const accountMenu = {
    session,
    onSignOut: () => {
      if (navigationLocked) return;
      if (contextDirty) setConfirmSignOut(true);
      else void logout.run(signOut);
    },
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
      boards={boards}
      discussions={discussions}
      people={people}
      unread={unread ?? 0}
      canCreateChannel={canCreateChannel}
      canOpenDm={!readOnly}
      allowed={new Set(availableNavigation.map((item) => item.section))}
      close={() => setDrawer(false)}
      onSearch={() => {
        if (!navigationLocked) search();
      }}
      switcher={
        <WorkspaceSwitcher
          org={org}
          workspace={workspace}
          tenancy={tenancy}
          organizations={session.organizations}
          allowCreate={allowCreate}
          inbox={section === "inbox"}
          open={open}
          createOrg={() => {
            setDrawer(false);
            setCreateOrg(true);
          }}
          create={() => {
            setDrawer(false);
            setCreate(true);
          }}
        />
      }
      collapse={
        !mobile && (
          <Button
            variant="quiet"
            size="sm"
            className="collapse"
            aria-label={
              collapsed
                ? t("appShell.expandSidebar")
                : t("appShell.collapseSidebar")
            }
            onClick={() => setCollapsed(!collapsed)}
          >
            <Icon path="M3 3h12v12H3z M7 3v12" />
          </Button>
        )
      }
    />
  );
  const content = (
    <main className="content" id="workspace-content" tabIndex={-1}>
      <div className="shell-notices">
        <Notices
          key={capabilities.notices
            ?.map(({ notice_id }) => notice_id)
            .join(":")}
          notices={capabilities.notices ?? []}
        />
        {isReadOnly(org, workspace) && (
          <aside className="notice">
            {org.suspended
              ? t("appShell.organizationSuspendedWorkspaceDataIsReadOnly")
              : t("appShell.workspaceArchivedDataIsReadOnly")}
          </aside>
        )}
      </div>
      <div className="shell-page">
        <WorkBarSlots.Provider value={{ title: barTitle, actions: barActions }}>
          {settings ? <SettingsPage>{children}</SettingsPage> : children}
        </WorkBarSlots.Provider>
      </div>
    </main>
  );
  return (
    <div
      className={`shell${collapsed ? " shell--collapsed" : ""}${work ? " shell--work" : settings ? " shell--settings" : ""}`}
    >
      <a
        className="skip-link"
        href="#workspace-content"
        onClick={(event) => {
          const content = document.getElementById("workspace-content");
          if (!content) return;
          // Move focus without adding an untracked fragment history entry.
          event.preventDefault();
          content.focus();
          content.scrollIntoView();
        }}
      >
        {t("nav.skip")}
      </a>
      <aside className="sidebar ui-sidebar" inert={navigationLocked}>
        {settings ? (
          <>
            <SettingsNav
              org={org}
              workspace={workspace}
              tenancy={tenancy}
              page={reference}
              close={() => setDrawer(false)}
            />
            <SidebarAccount
              {...accountMenu}
              accountPath={settingsPath(tenancy, org, workspace, "account")}
            />
          </>
        ) : (
          menu()
        )}
      </aside>
      <div className="shell-main">
        <TopBar
          section={section}
          workspace={workspace.name}
          title={title}
          reconnecting={reconnecting}
          onMenu={() => {
            if (!navigationLocked) setDrawer(true);
          }}
          onSearch={search}
          {...(work
            ? { titleSlot: setBarTitle, actionsSlot: setBarActions }
            : {})}
        />
        {settings ? <div className="settings-scroll">{content}</div> : content}
      </div>
      <Dialog
        open={drawer && !navigationLocked && !blocked && !confirmSignOut}
        close={() => setDrawer(false)}
        title={t("nav.title")}
        kind="navigation"
      >
        <div className="mobile-sidebar">
          {settings ? (
            <SettingsNav
              org={org}
              workspace={workspace}
              tenancy={tenancy}
              page={reference}
              close={() => setDrawer(false)}
            />
          ) : (
            menu(true)
          )}
        </div>
      </Dialog>
      <CommandPalette
        open={palette && !navigationLocked && !blocked && !confirmSignOut}
        close={() => setPalette(false)}
        commands={commands}
      />
      {blocked ? (
        <Dialog open title={t("context.discard")} close={blocked.reset}>
          <p>{t("context.leaveDetail")}</p>
          <div className="row operation-actions">
            <Button onClick={blocked.reset}>{t("common.cancel")}</Button>
            <Button
              variant="danger"
              onClick={() => {
                setConfirmSignOut(false);
                blocked.proceed();
              }}
            >
              {t("context.discard")}
            </Button>
          </div>
        </Dialog>
      ) : (
        confirmSignOut &&
        !navigationLocked && (
          <ConfirmAction
            title={t("context.discard")}
            detail={t("context.leaveDetail")}
            label={t("context.discard")}
            close={() => setConfirmSignOut(false)}
            perform={() => logout.run(signOut)}
          />
        )
      )}
      {tenancy === "multi_organization" && (
        <CreateOrganization
          open={createOrg}
          close={() => setCreateOrg(false)}
        />
      )}
      <CreateWorkspace
        open={create}
        close={() => setCreate(false)}
        org={org}
        tenancy={tenancy}
      />
    </div>
  );
}
