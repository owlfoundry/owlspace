import {
  isDiscussionBodyQuery,
  isLocalChannelState,
} from "./discussion-projection.ts";
import type { QueryClient } from "@tanstack/react-query";
import type { Schema } from "./session";
import { keyStartsWith } from "./workspace-cache.ts";

export type AuthorityScope = { org: string; workspace?: string };
type AuthorityChange = AuthorityScope & { accessLost?: boolean };
type Session = Schema<"SessionContext">;

function roles(session: Session) {
  return new Map(
    session.organizations.map((org) => [
      org.organization_id,
      {
        grant: JSON.stringify([org.role, org.suspended]),
        workspaces: new Map(
          org.workspaces.map((space) => [space.workspace_id, space]),
        ),
      },
    ]),
  );
}

export function authorityChanges(before: Session, after: Session) {
  const old = roles(before);
  const next = roles(after);
  const changed: AuthorityChange[] = [];
  for (const org of new Set([...old.keys(), ...next.keys()])) {
    const prev = old.get(org);
    const current = next.get(org);
    if (!prev || !current) {
      changed.push(current ? { org } : { org, accessLost: true });
      continue;
    }
    if (prev.grant !== current.grant) changed.push({ org });
    for (const workspace of new Set([
      ...prev.workspaces.keys(),
      ...current.workspaces.keys(),
    ])) {
      const oldWorkspace = prev.workspaces.get(workspace);
      const newWorkspace = current.workspaces.get(workspace);
      if (
        !oldWorkspace ||
        !newWorkspace ||
        oldWorkspace.effective_role !== newWorkspace.effective_role ||
        oldWorkspace.lifecycle !== newWorkspace.lifecycle
      )
        changed.push(
          !newWorkspace || newWorkspace.lifecycle === "deleted"
            ? { org, workspace, accessLost: true }
            : { org, workspace },
        );
    }
  }
  return changed;
}

export function createAuthorityEpochs() {
  let identity = 0;
  let authority = 0;
  const generations = new Map<string, number>();
  const scopeKey = ({ org, workspace }: AuthorityScope) =>
    JSON.stringify([org, workspace]);
  const scopeGeneration = (scope?: AuthorityScope) =>
    scope
      ? Math.max(
          generations.get(scopeKey({ org: scope.org })) ?? 0,
          generations.get(scopeKey(scope)) ?? 0,
        )
      : 0;
  return {
    identityEpoch: () => identity,
    authorityGeneration: () => authority,
    scopeGeneration,
    clearIdentity() {
      identity++;
      generations.clear();
    },
    update(before: Session, after: Session) {
      const changed = authorityChanges(before, after);
      if (changed.length) {
        authority++;
        for (const scope of changed)
          generations.set(scopeKey(scope), authority);
      }
      return changed;
    },
  };
}

export function organizationCloudQueries<T>(
  organizationAdmin: boolean,
  makeQuery: () => T,
): T[] {
  return organizationAdmin ? [makeQuery()] : [];
}

function parseScope(
  org: unknown,
  workspace?: unknown,
): AuthorityScope | undefined {
  if (typeof org === "string")
    return typeof workspace === "string" ? { org, workspace } : { org };
}

export function requestAuthorityScope(path: string) {
  const match = path.match(
    /^\/api\/browser\/organizations\/([^/]+)(?:\/workspaces\/([^/]+))?/,
  );
  return (match && parseScope(match[1], match[2])) || undefined;
}

const fleetFamilies = new Set<unknown>([
  "cloud-connections",
  "cloud-catalog",
  "cloud-webhook",
  "cloud-binding",
  "organization-machines",
  "workspace-machines",
  "machine-binding",
  "fleet-instructions",
  "fleet-group-memberships",
  "workspace-groups",
]);
export const isFleetAuthorityQuery = (key: readonly unknown[]) =>
  fleetFamilies.has(key[0]);

const orgFamilies = new Set<unknown>([
  "runtime-accounts",
  "cloud-connections",
  "cloud-catalog",
  "cloud-webhook",
  "organization-machines",
  "org-members",
  "oauth-grants",
  "pat-credentials",
  "webhook-defaults",
  "organization-guard",
  "organization-usage",
  "personal-file-usage",
  "space-files",
  "composio",
]);

export function queryAuthorityScope(
  key: readonly unknown[],
): AuthorityScope | undefined {
  const [family, first, second, third, fourth] = key;
  if (family === "agent-context")
    return parseScope(second, third === "workspace" ? fourth : undefined);
  if (family === "connectors")
    return parseScope(first, second === "workspace" ? third : undefined);
  if (family === "workspace" || family === "workspace-machines")
    return parseScope(first, second);
  if (family === "cloud-binding") return parseScope(first, third);
  if (orgFamilies.has(family)) return parseScope(first);
  const path = family === "invites" ? second : first;
  if (path && typeof path === "object" && "org" in path)
    return parseScope(
      path.org,
      family !== "invites" || first === "workspace"
        ? "workspace" in path
          ? path.workspace
          : undefined
        : undefined,
    );
}

const authorityFamilies = new Set<unknown>([
  ...orgFamilies,
  ...fleetFamilies,
  "workspace-members",
  "invites",
  "roster",
  "agent-context",
  "connectors",
]);
const permissionDomains = new Set<unknown>([
  "agent-folders",
  "channels",
  "channel-policy",
  "files",
  "hosted-pages",
  "roster",
  "fleet",
  "webhooks",
  "loop-guard-policy",
]);

export function clearDiscussionChildren(
  client: QueryClient,
  denied: readonly unknown[],
  prior: unknown,
) {
  const [, , , domain, owner, part, entry] = denied;
  if (
    denied[0] !== "workspace" ||
    (domain !== "cards" && domain !== "channels")
  )
    return;
  const list = domain === "cards" ? "comments" : "history";
  const ownerDenied = denied.length === 5;
  const entryDenied = isDiscussionBodyQuery(denied);
  if (!ownerDenied && !entryDenied && part !== list) return;
  // A card opened by number still owns discussion caches keyed by its UUID.
  const canonical =
    ownerDenied && prior && typeof prior === "object" && "id" in prior
      ? prior.id
      : undefined;
  const prefix = denied.slice(0, 4);
  for (const query of client.getQueryCache().findAll({
    predicate: ({ queryKey }) => {
      if (
        !keyStartsWith(queryKey, prefix) ||
        (queryKey[4] !== owner &&
          (canonical === undefined || queryKey[4] !== canonical))
      )
        return false;
      if (entryDenied)
        return queryKey[5] === "attachments" && queryKey[6] === entry;
      return (
        queryKey[5] === "attachments" ||
        isDiscussionBodyQuery(queryKey) ||
        isLocalChannelState(queryKey) ||
        (queryKey[5] === list && (ownerDenied || queryKey !== denied))
      );
    },
  })) {
    // Mounted observers must also lose their snapshot before the cache entry is removed.
    query.reset();
    client.getQueryCache().remove(query);
  }
}

export function clearRuntimeAuthorityCache(
  client: QueryClient,
  changes: AuthorityChange[],
) {
  if (!changes.length) return;
  // Remove old and in-flight data rather than refetching old observers.
  client.removeQueries({
    predicate: ({ queryKey }) => {
      const scope = queryAuthorityScope(queryKey);
      if (!scope) return false;
      const sensitive =
        isDiscussionBodyQuery(queryKey) ||
        (queryKey[0] === "workspace" &&
          queryKey[3] === "cards" &&
          (queryKey[5] === "comments" || queryKey[5] === "attachments")) ||
        authorityFamilies.has(queryKey[0]) ||
        (queryKey[0] === "workspace" && permissionDomains.has(queryKey[3]));
      return changes.some(
        (change) =>
          change.org === scope.org &&
          (!change.workspace || change.workspace === scope.workspace) &&
          (change.accessLost || sensitive),
      );
    },
  });
}

export function workspaceCandidates<T extends { account_id: string }>(
  canListOrg: boolean,
  organization: readonly T[] | undefined,
  roster: readonly T[] | undefined,
  existing: ReadonlySet<string>,
  ownAccount: string,
) {
  return ((canListOrg ? organization : undefined) ?? roster ?? []).filter(
    ({ account_id }) => account_id !== ownAccount && !existing.has(account_id),
  );
}
