import type { QueryClient } from "@tanstack/react-query";
import type { Schema } from "./session";

export function runtimeAuthorityFingerprint(session: Schema<"SessionContext">) {
  return JSON.stringify([
    session.account_id,
    session.organizations
      .map(
        (org) =>
          [
            org.organization_id,
            org.role,
            org.suspended,
            org.workspaces
              .map(
                (space) =>
                  [
                    space.workspace_id,
                    space.effective_role,
                    space.lifecycle,
                  ] as const,
              )
              .sort(([left], [right]) => left.localeCompare(right)),
          ] as const,
      )
      .sort(([left], [right]) => left.localeCompare(right)),
  ]);
}

export function organizationCloudQueries<T>(
  organizationAdmin: boolean,
  makeQuery: () => T,
): T[] {
  return organizationAdmin ? [makeQuery()] : [];
}

const runtimeQueryFamilies = new Set<unknown>([
  "cloud-connections",
  "cloud-catalog",
  "cloud-webhook",
  "cloud-binding",
  "organization-machines",
  "workspace-machines",
  "machine-binding",
  "fleet-instructions",
  "agent-context",
  "connectors",
  "composio",
]);

export function clearRuntimeAuthorityCache(client: QueryClient) {
  // Removing also destroys in-flight queries; resetting or invalidating would
  // refetch through observers that still have the previous grants.
  client.removeQueries({
    predicate: ({ queryKey }) => runtimeQueryFamilies.has(queryKey[0]),
  });
}
