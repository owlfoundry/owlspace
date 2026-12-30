import {
  isDiscussionBodyQuery,
  isLocalChannelState,
} from "./discussion-projection.ts";
import type { QueryClient } from "@tanstack/react-query";
import type { Schema } from "./session";
import type { AppQueryKey } from "./query-keys.ts";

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

export const isFleetAuthorityQuery = ([key]: AppQueryKey) =>
  key.realtime === "fleet";

export function queryAuthorityScope([key]: AppQueryKey):
  AuthorityScope | undefined {
  if (key.scope === "workspace")
    return { org: key.orgId, workspace: key.workspaceId };
  if (key.scope === "org") return { org: key.orgId };
}

export function clearDiscussionChildren(
  client: QueryClient,
  denied: AppQueryKey,
  prior: unknown,
) {
  const [key] = denied;
  if (
    key.scope !== "workspace" ||
    (key.domain !== "cards" && key.domain !== "channels")
  )
    return;
  const list = key.domain === "cards" ? "comments" : "history";
  const ownerDenied = key.resource === "detail";
  const entryDenied = isDiscussionBodyQuery(denied);
  if (!ownerDenied && !entryDenied && key.resource !== list) return;
  const owner = key.params?.ownerId;
  // A card opened by number still owns discussion caches keyed by its UUID.
  const canonical =
    ownerDenied && prior && typeof prior === "object" && "id" in prior
      ? prior.id
      : undefined;
  for (const query of client.getQueryCache().findAll({
    predicate: ({ queryKey }) => {
      const [candidate] = queryKey;
      if (
        candidate.scope !== "workspace" ||
        candidate.orgId !== key.orgId ||
        candidate.workspaceId !== key.workspaceId ||
        candidate.domain !== key.domain ||
        (candidate.params?.ownerId !== owner &&
          (canonical === undefined || candidate.params?.ownerId !== canonical))
      )
        return false;
      if (entryDenied)
        return (
          candidate.resource === "attachments" &&
          candidate.params?.entryId === key.params?.entryId
        );
      return (
        candidate.resource === "attachments" ||
        isDiscussionBodyQuery(queryKey) ||
        isLocalChannelState(queryKey) ||
        (candidate.resource === list && (ownerDenied || queryKey !== denied))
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
    predicate: ({ queryKey: [key] }) =>
      key.scope !== "account" &&
      changes.some(
        (change) =>
          change.org === key.orgId &&
          (!change.workspace ||
            (key.scope === "workspace" &&
              change.workspace === key.workspaceId)) &&
          (change.accessLost || key.sensitive),
      ),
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
