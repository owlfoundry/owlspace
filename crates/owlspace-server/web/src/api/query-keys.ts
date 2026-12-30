import type { Schema } from "./session";

export type Scope = { org: string; workspace: string };

type Policy = {
  sensitive?: true;
  realtime?: "fleet" | "organization-files";
  workspaceTopic?: false;
};
const ordinary = {};
const sensitive = { sensitive: true } as const;
const fleet = { ...sensitive, realtime: "fleet" } as const;
const organizationFiles = {
  ...sensitive,
  realtime: "organization-files",
} as const;
// These reads share Workspace authority, but have dedicated or broad hints
// rather than participating in generic Workspace domain invalidations.
const scoped = { ...sensitive, workspaceTopic: false } as const;
const scopedFleet = { ...fleet, workspaceTopic: false } as const;
const workspaceDomains = {
  "agent-context": scoped,
  "agent-folders": fleet,
  "auto-archive": ordinary,
  automation: ordinary,
  board: ordinary,
  boards: ordinary,
  cards: ordinary,
  "channel-policy": sensitive,
  channels: sensitive,
  "cloud-binding": scopedFleet,
  connectors: scoped,
  files: sensitive,
  fleet: fleet,
  "fleet-group-memberships": scopedFleet,
  "fleet-instructions": scopedFleet,
  "hosted-pages": sensitive,
  inbox: ordinary,
  invites: scoped,
  labels: ordinary,
  "loop-guard-policy": sensitive,
  "machine-binding": scopedFleet,
  milestones: ordinary,
  roster: sensitive,
  "runtime-preview": { workspaceTopic: false },
  "saved-view-default": ordinary,
  "saved-views": ordinary,
  webhooks: sensitive,
  "workspace-groups": scopedFleet,
  "workspace-machines": scopedFleet,
  "workspace-members": scoped,
  "workspace-roster": scoped,
} as const satisfies Record<string, Policy>;
const orgDomains = {
  "account-directory": sensitive,
  "agent-context": sensitive,
  "cloud-catalog": fleet,
  "cloud-connections": fleet,
  "cloud-webhook": fleet,
  composio: sensitive,
  connectors: sensitive,
  invites: sensitive,
  "oauth-grants": sensitive,
  "org-members": sensitive,
  "organization-guard": sensitive,
  "organization-machines": fleet,
  "organization-usage": organizationFiles,
  "pat-credentials": sensitive,
  "personal-file-usage": organizationFiles,
  "runtime-accounts": sensitive,
  "space-files": organizationFiles,
  "webhook-defaults": sensitive,
} as const satisfies Record<string, Policy>;

type AccountDomain =
  | "capabilities"
  | "connector-presets"
  | "invite"
  | "machine-binding-idle"
  | "workspace-guard-idle"
  | "notification-preferences"
  | "owlauth-config"
  | "push"
  | "session"
  | "setup";

type CardListQuery = NonNullable<
  import("../generated/browser-api").operations["list_cards"]["parameters"]["query"]
>;

type DiscussionParams = {
  ownerId: string;
  entryId: string;
  generation: number;
  revision: number | "latest";
};
type PathParams = { machineId: string; agentId: string };
type WebhookParams = { webhookId: string };
// Parameters are named and typed by domain. Partial objects also serve as
// TanStack filters (e.g. all history pages for one channel and generation).
type DomainParams = {
  "account-directory": { status: Schema<"AccountStatus"> };
  "agent-context": {
    accountId: string;
    layer: "organization" | "workspace" | "personal";
    id: string;
  };
  "agent-folders": { machineId: string };
  automation: { kind: string; entryId: string };
  board: { boardId: string; filter: CardListQuery };
  capabilities: { epoch: number; authenticated: boolean | undefined };
  cards: DiscussionParams & { includeArchived: boolean; filter: CardListQuery };
  channels: DiscussionParams & {
    mode: "tail" | "block" | "browse";
    start: number;
    cursor: import("./channel-history").HistoryCursor;
  };
  "cloud-binding": PathParams;
  "cloud-catalog": { machineId: string };
  "cloud-webhook": { machineId: string };
  composio: { revision: number; search: string };
  connectors: {
    connectionScope: Schema<"ConnectorScope">;
    connectorId: string;
    configurationRevision: number;
    catalogRevision: number;
  };
  files: { view: string; pathId: string; versionId: string };
  fleet: PathParams & { accountId: string };
  "fleet-instructions": PathParams;
  "hosted-pages": { basePath: string };
  inbox: {
    anchorKey: string;
    category: Schema<"NotificationCategory"> | null;
    unreadOnly: boolean;
    cursor: string | null;
    anchorKind: string | null;
    anchorId: string | null;
    archived: boolean;
  };
  invite: { token: string };
  "machine-binding": PathParams & {
    attemptId: number;
    generation: number;
    stepperKey: string;
  };
  "notification-preferences": { accountId: string };
  "organization-machines": { admin: boolean; accountId: string };
  push: { accountId: string };
  "runtime-accounts": { machineId: string; accountId: string };
  "runtime-preview": PathParams & { harness: string; generation: number };
  "saved-view-default": { boardId: string | null };
  session: { epoch: number };
  "space-files": { drive: "organization" | "personal"; pathId: string };
  "webhook-defaults": WebhookParams;
  webhooks: WebhookParams;
};

type WorkspaceDomain = keyof typeof workspaceDomains;
type OrgDomain = keyof typeof orgDomains;
type Domain = WorkspaceDomain | OrgDomain | AccountDomain;
type DomainResources = {
  "agent-context": "instructions" | "memory" | "skills";
  "agent-folders": "machine";
  "auto-archive": "policy";
  automation: "list" | "runs" | "changes";
  board: "cards" | "settings" | "columns";
  capabilities: "discovery";
  cards:
    | "all"
    | "views"
    | "detail"
    | "comments"
    | "attachments"
    | "discussion-detail"
    | "follow"
    | "artifacts"
    | "activity";
  "channel-policy": "policy";
  channels:
    | "list"
    | "detail"
    | "history"
    | "attachments"
    | "discussion-detail"
    | "acknowledgments"
    | "outbox";
  "cloud-binding": "detail";
  "cloud-catalog": "models";
  "cloud-webhook": "settings";
  composio: "config" | "toolkits";
  connectors: "list" | "detail";
  files: "usage" | "space" | "chat" | "version";
  fleet: "agents" | "machine-agents" | "runtime-usage";
  "fleet-instructions": "instructions";
  "hosted-pages": "list" | "limits";
  inbox:
    | "unread"
    | "section-pages"
    | "sections"
    | "done"
    | "inline-access"
    | "anchor";
  invite: "preview";
  "loop-guard-policy": "policy";
  "machine-binding": "detail" | "agent-stepper" | "connect-attempt";
  "machine-binding-idle": "disabled";
  "notification-preferences": "preferences";
  "organization-guard": "policy";
  "organization-usage": "usage";
  "owlauth-config": "config";
  "personal-file-usage": "usage";
  push: "subscription";
  roster: "mention-candidates";
  "runtime-preview": "catalog";
  "saved-view-default": "default";
  session: "current";
  setup: "status";
  "space-files": "space";
  "webhook-defaults": "list" | "deliveries";
  webhooks: "list" | "deliveries" | "inheritance";
  "workspace-guard-idle": "disabled";
};
type Resource<D extends Domain> = D extends keyof DomainResources
  ? DomainResources[D]
  : "list";
type Params<D extends Domain> = D extends keyof DomainParams
  ? Partial<DomainParams[D]>
  : never;
type Location =
  | { scope: "account" }
  | { scope: "org"; orgId: string }
  | { scope: "workspace"; orgId: string; workspaceId: string };
type Details<D extends Domain> = Policy & {
  domain: D;
  resource?: Resource<D> | undefined;
  params?: Params<D> | undefined;
};
type Descriptor = Location & { [D in Domain]: Details<D> }[Domain];
export type AppQueryKey = readonly [Descriptor];

declare module "@tanstack/react-query" {
  // eslint-disable-next-line no-unused-vars -- TanStack reads the augmented key type.
  interface Register {
    queryKey: AppQueryKey;
  }
}

function key<D extends Domain>(
  location: Location,
  domain: D,
  policy: Policy,
  resource?: Resource<D>,
  params?: Params<D>,
) {
  const details: Details<D> = { domain, ...policy };
  if (resource !== undefined) details.resource = resource;
  if (params !== undefined) details.params = params;
  return [{ ...location, ...details }] as AppQueryKey;
}

export const workspaceKey = <D extends WorkspaceDomain>(
  { org, workspace }: Scope,
  domain: D,
  resource?: Resource<NoInfer<D>>,
  params?: Params<NoInfer<D>>,
) =>
  key(
    { scope: "workspace", orgId: org, workspaceId: workspace },
    domain,
    domain === "cards" &&
      (resource === "comments" ||
        resource === "attachments" ||
        resource === "discussion-detail")
      ? sensitive
      : workspaceDomains[domain],
    resource,
    params,
  );

export const orgKey = <D extends OrgDomain>(
  orgId: string,
  domain: D,
  resource?: Resource<NoInfer<D>>,
  params?: Params<NoInfer<D>>,
) => key({ scope: "org", orgId }, domain, orgDomains[domain], resource, params);

export const accountKey = <D extends AccountDomain>(
  domain: D,
  resource: Resource<NoInfer<D>>,
  params?: Params<NoInfer<D>>,
) => key({ scope: "account" }, domain, ordinary, resource, params);
