import { queryClient, type Schema } from "../../api/session";
import { workspaceApi, workspaceKey, type Scope } from "../../api/workspace";

export const orgApi = "/api/browser/organizations/{org}/webhooks";

export const wsApi = `${workspaceApi}/webhooks` as const;

export const inheritApi = `${workspaceApi}/webhook-inheritance` as const;

export const orgRegistration = `${orgApi}/{webhook}` as const;

export const wsRegistration = `${wsApi}/{webhook}` as const;

export type Webhook = Schema<"OutboundWebhook">;

export const hookKey = (scope: Scope, defaults: boolean) =>
  defaults
    ? ["organization-webhooks", scope.org]
    : workspaceKey(scope, "webhooks");

export const refreshHooks = (scope: Scope, defaults: boolean) =>
  queryClient.invalidateQueries({ queryKey: hookKey(scope, defaults) });
