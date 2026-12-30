import { api, required, type Schema, type SessionProof } from "./session";
import { workspaceKey, type Scope } from "./workspace-cache";

const route =
  "/api/browser/organizations/{org}/workspaces/{workspace}/machines/{machine}/agent-folders";
type MachinePath = Scope & { machine: string };

export function agentFoldersOptions(path: MachinePath) {
  return {
    queryKey: workspaceKey(path, "agent-folders", path.machine),
    meta: { clearOnAccessLoss: true },
    staleTime: 0,
    gcTime: 0,
    retry: false as const,
    queryFn: async ({ signal }: { signal: AbortSignal }) =>
      required(
        await api.GET(route, { params: { path }, signal, cache: "no-store" }),
      ),
  };
}

export async function saveAgentFolders(
  path: MachinePath,
  body: Schema<"SetAgentFolders">,
  proof: SessionProof,
) {
  const result = await api.PUT(route, {
    params: { path },
    body,
    headers: proof(),
  });
  proof();
  if (
    result.response.status === 409 &&
    result.error &&
    "targets" in result.error
  )
    return result.error;
  return required(result);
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

export function folderLimit(
  lanes: Schema<"MultiFolderLane">[],
  harness: string | undefined,
  channel: string | undefined,
) {
  return lanes.some(
    (lane) =>
      lane.harness === harness &&
      (channel === undefined
        ? lane.allow_unspecified_channel
        : lane.channel === channel),
  )
    ? 64
    : 1;
}

export function sameFolders(left: readonly string[], right: readonly string[]) {
  return (
    left.length === right.length && left.every((path, i) => path === right[i])
  );
}
