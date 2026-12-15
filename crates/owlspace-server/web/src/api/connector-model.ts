import type { ConnectorScope } from "./connectors";
import type { Schema } from "./session";
import { ValidationError } from "../i18n/validation-error.ts";

export const connectorScopes = [
  "personal",
  "workspace",
  "organization",
] as const satisfies readonly ConnectorScope[];

export function connectorScope(value: string | null): ConnectorScope {
  return connectorScopes.find((scope) => scope === value) ?? "workspace";
}

export function connectorActions(
  connector: Schema<"ConnectorSummary">,
  writable: boolean,
  projectConfigured: boolean | undefined,
) {
  const composio = connector.driver_kind === "composio";
  const oauth = connector.auth_kind === "oauth2" || composio;
  const needsAuth = connector.status === "needs_auth";
  const pending =
    composio && connector.has_secret && !connector.oauth_connected;
  const providerAvailable = !composio || projectConfigured === true;
  return {
    connect:
      writable &&
      oauth &&
      connector.enabled &&
      needsAuth &&
      !connector.oauth_connected &&
      providerAvailable,
    check:
      writable &&
      pending &&
      connector.enabled &&
      needsAuth &&
      providerAvailable,
    disconnect:
      writable &&
      oauth &&
      providerAvailable &&
      (connector.oauth_connected || pending),
    refresh: writable && connector.enabled && !needsAuth && providerAvailable,
    status:
      !composio || !connector.enabled || connector.status === "error"
        ? undefined
        : projectConfigured === false
          ? "missingKey"
          : projectConfigured === undefined
            ? undefined
            : connector.oauth_connected
              ? "connected"
              : pending
                ? "pending"
                : "notConnected",
  } as const;
}

export function authorizeUrl(value: string) {
  try {
    const url = new URL(value);
    if (
      ["http:", "https:"].includes(url.protocol) &&
      !url.username &&
      !url.password
    )
      return url.href;
  } catch {
    // The callback link must be an absolute HTTP(S) URL.
  }
  throw new ValidationError("connectors.invalidAuthUrl");
}

export const connectorSlugPattern = "[a-z0-9]+(?:-[a-z0-9]+)*";

const validSlug = new RegExp(`^${connectorSlugPattern}$`);

export function validConnectorSlug(slug: string) {
  return slug.length <= 64 && validSlug.test(slug);
}

export function connectorSlug(name: string) {
  return name
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-|-$/g, "")
    .slice(0, 64)
    .replace(/-$/, "");
}

export const remoteAuth = [
  "none",
  "bearer",
  "custom_headers",
  "oauth2",
] as const;
export type RemoteAuth = (typeof remoteAuth)[number];
export const tokenMethods = [
  "none",
  "client_secret_basic",
  "client_secret_post",
] as const satisfies readonly Schema<"TokenEndpointAuthMethod">[];

export function remoteCredentials(
  auth: RemoteAuth,
  fields: FormData,
  replace: boolean,
  staticClient: boolean,
): Schema<"ConnectorCredentials"> | undefined {
  if (!replace) return undefined;
  if (auth === "bearer") {
    const bearer = String(fields.get("bearer") ?? "").trim();
    if (!bearer) throw new ValidationError("connectors.bearerRequired");
    return { bearer };
  }
  if (auth === "custom_headers") {
    const names = fields
      .getAll("header_name")
      .map((name) => String(name).trim().toLowerCase());
    const values = fields.getAll("header_value").map(String);
    if (
      !names.length ||
      names.some(
        (name, index) =>
          !name || !values[index] || names.indexOf(name) !== index,
      )
    ) {
      throw new ValidationError("connectors.headersRequired");
    }
    return {
      custom_headers: Object.fromEntries(
        names.map((name, index) => [name, values[index]!]),
      ),
    };
  }
  if (auth === "oauth2" && staticClient) {
    const method =
      tokenMethods.find((method) => method === fields.get("method")) ?? "none";
    const issuer = String(fields.get("issuer") ?? "").trim();
    const client_id = String(fields.get("client_id") ?? "").trim();
    const client_secret =
      method === "none" ? undefined : String(fields.get("client_secret") ?? "");
    if (!issuer || !client_id || (method !== "none" && !client_secret)) {
      throw new ValidationError("connectors.clientRequired");
    }
    const scopes = String(fields.get("scopes") ?? "")
      .trim()
      .split(/\s+/)
      .filter(Boolean);
    return {
      oauth_client: {
        issuer,
        client_id,
        ...(client_secret ? { client_secret } : {}),
        token_endpoint_auth_method: method,
        ...(scopes.length ? { scopes } : {}),
      },
    };
  }
  return undefined;
}
