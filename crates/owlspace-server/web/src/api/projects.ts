import type { Translate } from "../i18n/provider";
import { api, queryClient, required, type Schema } from "./session";
import { workspaceKey, type Scope } from "./workspace-cache";

const projectsRoute =
  "/api/browser/organizations/{org}/workspaces/{workspace}/projects";
export const projectRoute = `${projectsRoute}/{project}` as const;
export const projectMappingRoute =
  `${projectRoute}/machines/{machine}` as const;
export const projectsKey = (scope: Scope) => workspaceKey(scope, "project");

export function projectsOptions(scope: Scope) {
  return {
    queryKey: projectsKey(scope),
    meta: { clearOnAccessLoss: true },
    queryFn: async ({ signal }: { signal: AbortSignal }) =>
      required(
        await api.GET(projectsRoute, { params: { path: scope }, signal }),
      ),
  };
}

export function workspaceMachineOptions(scope: Scope) {
  return {
    queryKey: ["workspace-machines", scope.org, scope.workspace],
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

export function machineDirectoriesOptions(scope: Scope, machine: string) {
  return {
    queryKey: workspaceKey(scope, "project", "machine", machine),
    meta: { clearOnAccessLoss: true },
    queryFn: async ({ signal }: { signal: AbortSignal }) =>
      required(
        await api.GET(
          "/api/browser/organizations/{org}/workspaces/{workspace}/machines/{machine}/project-directories",
          { params: { path: { ...scope, machine } }, signal },
        ),
      ),
  };
}

export function createProject(
  scope: Scope,
  body: Schema<"CreateWorkspaceProject">,
  headers?: Record<string, string>,
) {
  return api
    .POST(projectsRoute, {
      params: { path: scope },
      body,
      ...(headers && { headers }),
    })
    .then(required);
}

/** One dialog's create-and-use operation keeps its receipt across binding retries. */
export function projectCreation(scope: Scope) {
  let saved: Schema<"WorkspaceProject"> | undefined;
  return async (
    body: Schema<"CreateWorkspaceProject">,
    onCreated: (_project: Schema<"WorkspaceProject">) => void,
    useProject?: (_id: string) => Promise<void>,
  ) => {
    if (!saved) {
      saved = await createProject(scope, body);
      onCreated(saved);
      void refreshProjects(scope);
    }
    await useProject?.(saved.project_id);
  };
}

export function refreshProjects(scope: Scope) {
  return queryClient.invalidateQueries({ queryKey: projectsKey(scope) });
}

export const localMachine = (machine: Schema<"MachineRegistration">) =>
  machine.kind === "local_daemon";

export function folderCountLabel(t: Translate, count: number) {
  return count === 1
    ? t("projectPicker.oneFolder")
    : t("projectPicker.folderCount", { count });
}

export function rootAlias(name: string, used: Iterable<string>) {
  const taken = new Set(used);
  let alias = name;
  for (let i = 2; taken.has(alias); i++) {
    const suffix = ` (${i})`;
    alias = `${Array.from(name)
      .slice(0, 128 - suffix.length)
      .join("")
      .trimEnd()}${suffix}`;
  }
  return alias;
}
