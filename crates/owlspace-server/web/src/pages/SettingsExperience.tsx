import { useQuery } from "@tanstack/react-query";
import { lazy, Suspense, useState } from "react";
import { Navigate, useLocation } from "react-router";
import type { Schema } from "../api/session";
import { SurfaceSkeleton } from "../components/ui/Loading";
import { workspaceMachineOptions } from "../api/projects";
import { readable } from "../api/workspace";
import { SettingsShell } from "../shell/SettingsShell";
import {
  settingsWorkspace,
  workspacePath,
  uuid,
  type resolveSettings,
  type Org,
  type Tenancy,
  type Workspace,
} from "../routes";
import {
  Account,
  OrganizationGeneral,
  OrganizationLimits,
  WorkspaceSettings,
} from "./Workspace";
import { Members, OrganizationMemberships } from "./Members";
import { Credentials } from "./Credentials";
import { OrganizationWorkspaces } from "./OrganizationWorkspaces";
import { ConnectorOAuthNotice } from "./connectors/OAuthNotice";

const AgentContext = lazy(() =>
  import("./AgentContext").then(({ AgentContext }) => ({
    default: AgentContext,
  })),
);
const Connectors = lazy(() =>
  import("./Connectors").then(({ Connectors }) => ({ default: Connectors })),
);
const DispatchGroups = lazy(() =>
  import("./Fleet").then(({ DispatchGroupsPage }) => ({
    default: DispatchGroupsPage,
  })),
);
const Projects = lazy(() =>
  import("./Projects").then(({ Projects }) => ({ default: Projects })),
);
const Machines = lazy(() =>
  import("./Machines").then(({ MachinesPage }) => ({ default: MachinesPage })),
);
const Automation = lazy(() =>
  import("./Automation").then(({ Automation }) => ({ default: Automation })),
);
const Webhooks = lazy(() =>
  import("./Webhooks").then(({ Webhooks }) => ({ default: Webhooks })),
);

export function SettingsExperience({
  resolution,
  session,
  capabilities,
  recent,
}: {
  resolution: NonNullable<ReturnType<typeof resolveSettings>>;
  session: Schema<"SessionContext">;
  capabilities: Schema<"CapabilitiesResponse">;
  recent: string | null;
}) {
  const where = useLocation();
  const [locked, setLocked] = useState(false);
  const [dirty, setDirty] = useState(false);
  const { target, redirect } = resolution;
  const { org, scope, page } = target;
  const { account_id: account } = session;
  const tenancy = capabilities.tenancy_mode;
  const context = {
    account,
    tenancy,
    onLockChange: setLocked,
    onDirtyChange: setDirty,
  };
  const contextWorkspace = settingsWorkspace(
    target,
    tenancy,
    recent,
    account,
    where.state,
  );
  const inherited = contextWorkspace.workspace;
  const legacy = resolution.legacyMachineWorkspace;
  const query = new URLSearchParams(where.search);
  const oldMachine = [query.get("machine"), query.get("connection")].find(
    (id): id is string => !!id && uuid.test(id),
  );
  if (
    redirect &&
    legacy &&
    org?.role === "viewer" &&
    legacy.effective_role !== "viewer" &&
    oldMachine
  ) {
    return (
      <LegacyMachineRedirect
        {...{ org, tenancy, redirect }}
        workspace={legacy}
        machine={oldMachine}
      />
    );
  }
  if (redirect)
    return (
      <Navigate
        to={redirect + where.hash}
        replace
        state={contextWorkspace.state}
      />
    );
  return (
    <SettingsShell
      {...{ target, tenancy, session, capabilities, recent, dirty, locked }}
    >
      {(signOut) => (
        <div
          key={`${account}:${org?.organization_id ?? ""}:${scope === "workspace" ? target.workspace.workspace_id : ""}:${scope}:${page}`}
        >
          <Suspense fallback={<SurfaceSkeleton kind="settings" />}>
            {target.scope === "personal" && (
              <>
                {target.page === "profile" && (
                  <>
                    <ConnectorOAuthNotice
                      account={account}
                      organizations={session.organizations}
                      tenancy={tenancy}
                    />
                    <Account
                      session={session}
                      org={target.org}
                      spaceFilesEnabled={capabilities.space_files_enabled}
                      local={capabilities.auth_local_password}
                      signOut={signOut}
                      onDirtyChange={setDirty}
                      onLockChange={setLocked}
                    />
                  </>
                )}
                {target.page === "credentials" && (
                  <Credentials session={session} org={target.org} />
                )}
                {target.page === "for-agents" && target.org && (
                  <AgentContext
                    {...context}
                    org={target.org}
                    inheritanceWorkspace={inherited}
                    layer="personal"
                  />
                )}
                {target.page === "connectors" && target.org && (
                  <Connectors
                    account={account}
                    org={target.org}
                    scope="personal"
                  />
                )}
              </>
            )}
            {target.scope === "organization" && (
              <>
                {target.page === "general" && (
                  <OrganizationGeneral org={target.org} tenancy={tenancy} />
                )}
                {target.page === "workspaces" && (
                  <OrganizationWorkspaces org={target.org} tenancy={tenancy} />
                )}
                {target.page === "members" && (
                  <OrganizationMemberships
                    org={target.org}
                    tenancy={tenancy}
                    session={session}
                    passwordReset={capabilities.auth_local_password}
                  />
                )}
                {target.page === "machines" && (
                  <Machines
                    org={target.org}
                    tenancy={tenancy}
                    account={account}
                  />
                )}
                {target.page === "agent-context" && (
                  <AgentContext
                    {...context}
                    layer="organization"
                    org={target.org}
                  />
                )}
                {target.page === "connectors" && (
                  <Connectors
                    account={account}
                    org={target.org}
                    scope="organization"
                  />
                )}
                {target.page === "webhooks" && <Webhooks org={target.org} />}
                {target.page === "limits" && (
                  <OrganizationLimits org={target.org} />
                )}
              </>
            )}
            {target.scope === "workspace" && (
              <>
                {(target.page === "general" || target.page === "limits") && (
                  <WorkspaceSettings
                    {...target}
                    tenancy={tenancy}
                    page={target.page}
                  />
                )}
                {target.page === "members" && (
                  <Members {...target} tenancy={tenancy} session={session} />
                )}
                {target.page === "projects" && (
                  <Projects {...target} tenancy={tenancy} />
                )}
                {target.page === "dispatch-groups" && (
                  <DispatchGroups
                    {...target}
                    tenancy={tenancy}
                    account={account}
                  />
                )}
                {target.page === "agent-context" && (
                  <AgentContext {...context} {...target} layer="workspace" />
                )}
                {target.page === "automation" && (
                  <Automation {...target} tenancy={tenancy} />
                )}
                {target.page === "connectors" && (
                  <Connectors
                    account={account}
                    org={target.org}
                    workspace={target.workspace}
                    scope="workspace"
                  />
                )}
                {target.page === "webhooks" && (
                  <Webhooks org={target.org} workspace={target.workspace} />
                )}
              </>
            )}
          </Suspense>
        </div>
      )}
    </SettingsShell>
  );
}

function LegacyMachineRedirect({
  org,
  workspace,
  tenancy,
  redirect,
  machine,
}: {
  org: Org;
  workspace: Workspace;
  tenancy: Tenancy;
  redirect: string;
  machine: string;
}) {
  const where = useLocation();
  const query = useQuery(
    workspaceMachineOptions({
      org: org.organization_id,
      workspace: workspace.workspace_id,
    }),
  );
  if (query.isPending) return <SurfaceSkeleton kind="settings" />;
  const projected = readable(query)?.some(
    (row) => row.machine_id === machine && !row.owned_by_me,
  );
  const path = projected
    ? `${workspacePath(tenancy, org, workspace, "agents")}?machine=${machine}`
    : redirect;
  return <Navigate to={path + where.hash} replace state={where.state} />;
}
