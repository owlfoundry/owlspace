import { orgKey } from "../../api/query-keys.ts";
import { queryClient, type Schema } from "../../api/session";
import { workspaceApi, workspaceKey, type Scope } from "../../api/workspace";
import type { Workspace } from "../../routes";

export const orgApi = "/api/browser/organizations/{org}/webhooks";

export const wsApi = `${workspaceApi}/webhooks` as const;

export const inheritApi = `${workspaceApi}/webhook-inheritance` as const;

export const orgRegistration = `${orgApi}/{webhook}` as const;

export const wsRegistration = `${wsApi}/{webhook}` as const;

export type Webhook = Schema<"OutboundWebhook">;

export type WebhookScope = Scope | { org: string };

export const hookKey = (
  scope: WebhookScope,
  resource?: "list" | "deliveries",
  webhookId?: string,
) => {
  const params = webhookId === undefined ? undefined : { webhookId };
  return "workspace" in scope
    ? workspaceKey(scope, "webhooks", resource, params)
    : orgKey(scope.org, "webhook-defaults", resource, params);
};

export const refreshHooks = (scope: WebhookScope) =>
  queryClient.invalidateQueries({ queryKey: hookKey(scope) });

export function normalizeWorkspaceIds(ids: readonly string[]) {
  return [...new Set(ids)].sort();
}

export function sameWorkspaceTarget(
  a: readonly string[] | null | undefined,
  b: readonly string[] | null | undefined,
) {
  if (a == null && b == null) return true;
  if (a == null || b == null) return false;
  const left = normalizeWorkspaceIds(a);
  const right = normalizeWorkspaceIds(b);
  return (
    left.length === right.length &&
    left.every((value, index) => value === right[index])
  );
}

export type ResolvedWorkspaceTarget = {
  id: string;
  name: string;
  archived: boolean;
  listed: boolean;
};

export function resolveWorkspaceTargets(
  targetIds: readonly string[] | null,
  workspaces: readonly Workspace[],
): ResolvedWorkspaceTarget[] | null {
  if (targetIds === null) return null;
  const byId = new Map(
    workspaces.map((space) => [space.workspace_id, space] as const),
  );
  return normalizeWorkspaceIds(targetIds).map((id) => {
    const space = byId.get(id);
    if (!space) return { id, name: id, archived: false, listed: false };
    return {
      id,
      name: space.name,
      archived: space.lifecycle === "archived",
      listed: true,
    };
  });
}
