import { authorizeUrl } from "../../api/connector-model";
import type { Schema } from "../../api/session";

// One lock for row mutations: a redirect must never race another write or a newly opened dialog.
export function createConnectorActionOwner(
  busyChanged: (_busy: boolean) => void,
) {
  let active: symbol | undefined;
  return {
    busy: () => active !== undefined,
    cancel() {
      if (active === undefined) return;
      active = undefined;
      busyChanged(false);
    },
    async run(operation: (_owns: () => boolean) => Promise<true | void>) {
      if (active !== undefined) return;
      const token = Symbol();
      active = token;
      busyChanged(true);
      const owns = () => active === token;
      let redirected: true | void = undefined;
      try {
        redirected = await operation(owns);
      } finally {
        if (owns() && !redirected) {
          active = undefined;
          busyChanged(false);
        }
      }
    },
  };
}

type Connector = Schema<"ConnectorSummary">;
type OAuthPhase = "before" | "after";

// A successful Composio start writes only the pending binding and clears the catalog.
// It advances the configuration revision once; ordinary edits are never a match.
export function matchesConnectorOAuthTarget(
  before: Connector,
  latest: Connector | undefined,
  phase: OAuthPhase,
) {
  if (!latest || latest.id !== before.id) return false;
  if (latest.configuration_revision === before.configuration_revision)
    return true;
  return (
    phase === "after" &&
    before.driver_kind === "composio" &&
    latest.configuration_revision === before.configuration_revision + 1 &&
    latest.has_secret &&
    !latest.oauth_connected &&
    latest.status === "needs_auth" &&
    latest.tool_count === 0 &&
    latest.last_error == null &&
    latest.catalog_refreshed_at == null &&
    (
      [
        "organization_id",
        "workspace_id",
        "scope",
        "driver_kind",
        "auth_kind",
        "enabled",
        "composio_toolkit_slug",
        "endpoint_url",
        "slug",
        "title",
        "description",
        "preset_key",
        "oauth_has_static_client",
      ] as const
    ).every((field) => before[field] === latest[field])
  );
}

export async function redirectConnectorOAuth({
  owns,
  matches,
  prove,
  start,
  redirect,
}: {
  owns: () => boolean;
  matches: (_phase: OAuthPhase) => boolean;
  prove: () => unknown;
  start: () => Promise<Schema<"ConnectorOAuthStart">>;
  redirect: (_url: string, _expiresAt: string) => void;
}) {
  if (!owns() || !matches("before")) return;
  prove();
  const { authorization_url, expires_at } = await start();
  if (!owns() || !matches("after")) return;
  prove();
  redirect(authorizeUrl(authorization_url), expires_at);
  return true as const;
}
