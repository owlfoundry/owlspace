import { orgKey, workspaceKey } from "./query-keys.ts";
import { infiniteQueryOptions, queryOptions } from "@tanstack/react-query";
import { ApiError, api, required, type Schema } from "./session";
import { workspaceApi, type Scope } from "./workspace";
import { ValidationError } from "../i18n/validation-error";

export type ConnectorScope = Schema<"ConnectorScope">;
export type ConnectorLocation =
  | (Scope & { scope: "workspace" })
  | {
      org: string;
      scope: Exclude<ConnectorScope, "workspace">;
      workspace?: never;
    };
const organization = "/api/browser/organizations/{org}/connectors";
const workspace = `${workspaceApi}/connectors` as const;
const config = `${organization}/composio/config` as const;

const collection = ({
  scope,
}: ConnectorLocation): typeof workspace | typeof organization =>
  scope === "workspace" ? workspace : organization;

const target = (location: ConnectorLocation, connector: string) => ({
  base: collection(location),
  params: {
    path: { ...connectorAuthorityScope(location), connector },
  },
});

const connectorKey = (
  location: ConnectorLocation,
  resource: "list" | "detail",
  params?: {
    connectorId?: string;
    configurationRevision?: number;
    catalogRevision?: number;
  },
) => {
  const scoped = { connectionScope: location.scope, ...params };
  return location.scope === "workspace"
    ? workspaceKey(location, "connectors", resource, scoped)
    : orgKey(location.org, "connectors", resource, scoped);
};
export const connectorDetailsKey = (location: ConnectorLocation, id?: string) =>
  connectorKey(
    location,
    "detail",
    id === undefined ? undefined : { connectorId: id },
  );

export const connectorAuthorityScope = ({
  org,
  scope,
  workspace,
}: ConnectorLocation) => (scope === "workspace" ? { org, workspace } : { org });
export const connectorListOptions = (location: ConnectorLocation) =>
  queryOptions({
    queryKey: connectorKey(location, "list"),
    queryFn: ({ signal }: { signal: AbortSignal }) =>
      listConnectors(location, signal),
    meta: { clearOnAccessLoss: true },
  });
export const connectorDetailOptions = (
  location: ConnectorLocation,
  item: Schema<"ConnectorSummary">,
) =>
  queryOptions({
    queryKey: connectorKey(location, "detail", {
      connectorId: item.id,
      configurationRevision: item.configuration_revision,
      catalogRevision: item.catalog_revision,
    }),
    queryFn: ({ signal }: { signal: AbortSignal }) =>
      connectorDetail(location, item.id, signal),
    meta: { clearOnAccessLoss: true },
  });
export const composioKey = (org: string) => orgKey(org, "composio");
export const composioConfigOptions = (org: string) =>
  queryOptions({
    queryKey: orgKey(org, "composio", "config"),
    queryFn: ({ signal }: { signal: AbortSignal }) =>
      composioConfig(org, signal),
    meta: { clearOnAccessLoss: true },
  });

export async function listConnectors(
  location: ConnectorLocation,
  signal: AbortSignal,
) {
  const { scope } = location;
  return required(
    await api.GET(collection(location), {
      params: { path: connectorAuthorityScope(location), query: { scope } },
      signal,
    }),
  );
}

export async function connectorDetail(
  location: ConnectorLocation,
  id: string,
  signal: AbortSignal,
) {
  const { base, params } = target(location, id);
  return required(
    await api.GET(`${base}/{connector}` as const, { params, signal }),
  );
}

export async function listPresets(signal: AbortSignal) {
  return required(await api.GET("/api/browser/connectors/presets", { signal }));
}

export async function createConnector(
  location: ConnectorLocation,
  body: Schema<"CreateConnector">,
) {
  return connectorWrite(
    await api.POST(collection(location), {
      params: { path: connectorAuthorityScope(location) },
      body,
    }),
  );
}

export async function updateConnector(
  location: ConnectorLocation,
  id: string,
  body: Schema<"UpdateConnector">,
) {
  const { base, params } = target(location, id);
  return connectorWrite(
    await api.PATCH(`${base}/{connector}` as const, { params, body }),
  );
}

function connectorWrite<T>(result: {
  data?: T;
  response: Response;
  error?: unknown;
}) {
  const { response, error } = result;
  if (
    response.status === 409 &&
    typeof error === "object" &&
    error !== null &&
    "code" in error &&
    error.code === "connector_slug_exists"
  ) {
    throw new ValidationError("connectors.slugTaken");
  }
  return required(result);
}

export async function deleteConnector(
  location: ConnectorLocation,
  id: string,
  expected_revision: number,
) {
  const { base, params } = target(location, id);
  const { response } = await api.DELETE(`${base}/{connector}` as const, {
    params: { ...params, query: { expected_revision } },
  });
  if (!response.ok) throw new ApiError(response.status);
}

export async function refreshConnector(
  location: ConnectorLocation,
  id: string,
) {
  const { base, params } = target(location, id);
  const result = await api.POST(`${base}/{connector}/refresh` as const, {
    params,
  });
  return needsAuth(result) ? null : required(result);
}

export async function startConnectorOAuth(
  location: ConnectorLocation,
  id: string,
) {
  const { base, params } = target(location, id);
  return required(
    await api.POST(`${base}/{connector}/oauth/start` as const, { params }),
  );
}

export async function checkConnectorOAuth(
  location: ConnectorLocation,
  id: string,
) {
  const { base, params } = target(location, id);
  const result = await api.POST(`${base}/{connector}/oauth/check` as const, {
    params,
  });
  return needsAuth(result) ? null : required(result);
}

function needsAuth({
  response,
  error,
}: {
  response: Response;
  error?: unknown;
}) {
  return (
    response.status === 409 &&
    typeof error === "object" &&
    error !== null &&
    "code" in error &&
    error.code === "needs_auth"
  );
}

export async function disconnectConnector(
  location: ConnectorLocation,
  id: string,
  expected_revision: number,
) {
  const { base, params } = target(location, id);
  return required(
    await api.POST(`${base}/{connector}/oauth/disconnect` as const, {
      params: { ...params, query: { expected_revision } },
    }),
  );
}

export async function composioConfig(org: string, signal: AbortSignal) {
  return required(await api.GET(config, { params: { path: { org } }, signal }));
}

export async function setComposioKey(
  org: string,
  body: Schema<"PutComposioConfig">,
) {
  return required(await api.PUT(config, { params: { path: { org } }, body }));
}

export async function deleteComposioKey(
  org: string,
  expected_revision: number,
) {
  const { response } = await api.DELETE(config, {
    params: { path: { org }, query: { expected_revision } },
  });
  if (!response.ok) throw new ApiError(response.status);
}

export const composioToolkitOptions = (
  org: string,
  revision: number,
  search: string,
) =>
  infiniteQueryOptions({
    queryKey: orgKey(org, "composio", "toolkits", { revision, search }),
    queryFn: ({ pageParam, signal }) =>
      composioToolkits(org, search, pageParam, signal),
    initialPageParam: undefined as string | undefined,
    getNextPageParam: (page) => page.next_cursor ?? undefined,
    meta: { clearOnAccessLoss: true },
  });

export async function composioToolkits(
  org: string,
  search: string,
  cursor: string | undefined,
  signal: AbortSignal,
) {
  return required(
    await api.GET(`${organization}/composio/toolkits`, {
      params: {
        path: { org },
        query: {
          ...(search ? { search } : {}),
          ...(cursor ? { cursor } : {}),
          limit: 20,
        },
      },
      signal,
    }),
  );
}
