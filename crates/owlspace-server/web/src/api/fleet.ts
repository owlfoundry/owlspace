import { queryOptions, useQueries, useQuery } from "@tanstack/react-query";
import {
  agentsQuery,
  organizationSettingsPath,
  settingsPath,
  workspacePath,
  type Org,
  type Tenancy,
  type Workspace,
} from "../routes";
import { cloudOrg, cloudWork } from "./cloud";
import { orgKey, workspaceKey, type Scope } from "./query-keys";
import {
  isFleetAuthorityQuery,
  organizationCloudQueries,
  queryAuthorityScope,
} from "./runtime-authority";
import { api, ensureOk, queryClient, required, type Schema } from "./session";
import { workspaceApi } from "./workspace";

export type AgentPath = Scope & { machine: string; agent: string };
export type BindingPath = Omit<AgentPath, "agent">;
export type OrganizationFleetProps = {
  org: Org;
  tenancy: Tenancy;
  account: string;
};

export function fleetPath(
  {
    tenancy,
    org,
    workspace,
  }: { tenancy: Tenancy; org: Org; workspace: Workspace },
  page: "machines" | "agents" | "dispatch-groups",
  filter: Record<string, string> = {},
) {
  const path =
    page === "machines"
      ? organizationSettingsPath(tenancy, org, "machines")
      : page === "agents"
        ? workspacePath(tenancy, org, workspace, "agents")
        : settingsPath(tenancy, org, workspace, page);
  const params = new URLSearchParams(
    page === "machines"
      ? { workspace: workspace.workspace_id, ...filter }
      : filter,
  );
  return page === "agents"
    ? path + agentsQuery(params.toString())
    : params.size
      ? `${path}?${params}`
      : path;
}

export function refreshRuntime(org: string, workspace?: string) {
  return queryClient.invalidateQueries({
    predicate: ({ queryKey }) => {
      const path = queryAuthorityScope(queryKey);
      return (
        path?.org === org &&
        (!workspace || !path.workspace || path.workspace === workspace) &&
        isFleetAuthorityQuery(queryKey)
      );
    },
  });
}

export function useOrganizationFleet(
  props: OrganizationFleetProps,
  includeLocal: boolean,
) {
  const { org } = props;
  const admin = org.role === "owner" || org.role === "admin";
  const registrations = useOrganizationMachines(props, includeLocal);
  const cloud = useCloudConnections(org.organization_id, admin);
  return {
    registrations,
    cloud,
    refresh: () => refreshRuntime(org.organization_id),
  };
}

export function useCloudConnections(org: string, admin: boolean) {
  const [cloud] = useQueries({
    queries: organizationCloudQueries(admin, () =>
      cloudConnectionsOptions(org),
    ),
  });
  return cloud;
}

export function useOrganizationMachines(
  { org, account }: { org: Org; account: string },
  enabled = true,
) {
  const admin = org.role === "owner" || org.role === "admin";
  return useQuery({
    queryKey: orgKey(org.organization_id, "organization-machines", "list", {
      admin,
      accountId: account,
    }),
    meta: { clearOnAccessLoss: true },
    enabled: enabled && org.role !== "viewer",
    queryFn: async ({ signal }) =>
      required(
        await api.GET("/api/browser/organizations/{org}/machines", {
          params: { path: { org: org.organization_id } },
          signal,
        }),
      ),
  });
}

export function workspaceMachineOptions(scope: Scope) {
  return {
    queryKey: workspaceKey(scope, "workspace-machines", "list"),
    meta: { clearOnAccessLoss: true },
    queryFn: async ({ signal }: { signal: AbortSignal }) =>
      required(
        await api.GET(
          "/api/browser/organizations/{org}/workspaces/{workspace}/machines",
          { params: { path: scope }, signal },
        ),
      ),
  };
}

export const workspaceAgentsOptions = (scope: Scope) =>
  queryOptions({
    queryKey: workspaceKey(scope, "fleet", "agents"),
    meta: { clearOnAccessLoss: true },
    queryFn: async ({ signal }) =>
      required(
        await api.GET(`${workspaceApi}/agents`, {
          params: { path: scope },
          signal,
        }),
      ),
  });

export const machineAgentsOptions = (scope: Scope, machine: string) =>
  queryOptions({
    queryKey: workspaceKey(scope, "fleet", "machine-agents", {
      machineId: machine,
    }),
    meta: { clearOnAccessLoss: true },
    queryFn: async ({ signal }) =>
      required(
        await api.GET(`${workspaceApi}/machines/{machine}/agents`, {
          params: { path: { ...scope, machine } },
          signal,
        }),
      ),
  });

export function cloudBindingOptions(
  scope: Scope,
  machine: string,
  agent: string,
) {
  return {
    queryKey: workspaceKey(scope, "cloud-binding", "detail", {
      machineId: machine,
      agentId: agent,
    }),
    meta: { clearOnAccessLoss: true },
    queryFn: async ({ signal }: { signal: AbortSignal }) =>
      required(
        await api.GET(`${cloudWork}/binding/{agent_id}`, {
          params: { path: { ...scope, agent_id: agent } },
          signal,
        }),
      ),
  };
}

export const cloudConnectionsOptions = (org: string) =>
  queryOptions({
    queryKey: orgKey(org, "cloud-connections", "list"),
    meta: { clearOnAccessLoss: true },
    queryFn: async ({ signal }) =>
      required(
        await api.GET(`${cloudOrg}/connections`, {
          params: { path: { org } },
          signal,
        }),
      ),
  });

export function updateCloudConnection(
  org: string,
  connection: Schema<"CloudConnection">,
  rotated = false,
) {
  queryClient.setQueryData<Schema<"CloudConnection">[]>(
    cloudConnectionsOptions(org).queryKey,
    (rows) => [
      ...(rows ?? []).filter((row) => row.machine_id !== connection.machine_id),
      connection,
    ],
  );
  if (rotated) {
    void queryClient.resetQueries({
      predicate: ({ queryKey: [key] }) =>
        key.scope !== "account" &&
        key.orgId === org &&
        (key.domain === "cloud-catalog" ||
          key.domain === "cloud-webhook" ||
          key.domain === "cloud-binding") &&
        key.params?.machineId === connection.machine_id,
    });
  }
}

export function schedulingInstructionsOptions(path: BindingPath | AgentPath) {
  return {
    queryKey: workspaceKey(path, "fleet-instructions", "instructions", {
      machineId: path.machine,
      ...("agent" in path && { agentId: path.agent }),
    }),
    meta: { clearOnAccessLoss: true },
    queryFn: async ({ signal }: { signal: AbortSignal }) =>
      required(
        "agent" in path
          ? await api.GET(
              "/api/browser/organizations/{org}/workspaces/{workspace}/machines/{machine}/agents/{agent}/instructions",
              { params: { path }, signal },
            )
          : await api.GET(
              "/api/browser/organizations/{org}/workspaces/{workspace}/machines/{machine}/instructions",
              { params: { path }, signal },
            ),
      ),
  };
}

export async function updateSchedulingInstructions(
  path: BindingPath | AgentPath,
  instructions: string,
) {
  const body = { instructions };
  const { response } =
    "agent" in path
      ? await api.PUT(
          "/api/browser/organizations/{org}/workspaces/{workspace}/machines/{machine}/agents/{agent}/instructions",
          { params: { path }, body },
        )
      : await api.PUT(
          "/api/browser/organizations/{org}/workspaces/{workspace}/machines/{machine}/instructions",
          { params: { path }, body },
        );
  ensureOk(response);
}

export function machineBindingOptions(path: BindingPath) {
  return {
    queryKey: workspaceKey(path, "machine-binding", "detail", {
      machineId: path.machine,
    }),
    meta: { clearOnAccessLoss: true },
    queryFn: async ({ signal }: { signal: AbortSignal }) =>
      required(
        await api.GET(
          "/api/browser/organizations/{org}/workspaces/{workspace}/machines/{machine}",
          { params: { path }, signal },
        ),
      ),
  };
}
