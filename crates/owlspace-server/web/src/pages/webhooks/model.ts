import { queryClient, type Schema } from "../../api/session";
import { workspaceApi, workspaceKey, type Scope } from "../../api/workspace";

export const orgApi = "/api/browser/organizations/{org}/webhooks";

export const wsApi = `${workspaceApi}/webhooks` as const;

export const inheritApi = `${workspaceApi}/webhook-inheritance` as const;

export const orgRegistration = `${orgApi}/{webhook}` as const;

export const wsRegistration = `${wsApi}/{webhook}` as const;

export type Webhook = Schema<"OutboundWebhook">;

export type WebhookScope = Scope | { org: string };

export const hookKey = (scope: WebhookScope) =>
  "workspace" in scope
    ? workspaceKey(scope, "webhooks")
    : ["webhook-defaults", scope.org];

export const refreshHooks = (scope: WebhookScope) =>
  queryClient.invalidateQueries({ queryKey: hookKey(scope) });
