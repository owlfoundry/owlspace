import { ApiError, api, required, type Schema } from "./session";
import { workspaceApi, type Scope } from "./workspace";

export type ConnectorScope = Schema<"ConnectorScope">;
export type ConnectorLocation = Scope & { scope: ConnectorScope };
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
    path: { org: location.org, workspace: location.workspace, connector },
  },
});

export const connectorsKey = (org: string) => ["connectors", org] as const;
export const composioKey = (org: string) => ["composio", org] as const;

export async function listConnectors(
  location: ConnectorLocation,
  signal: AbortSignal,
) {
  const { org, workspace, scope } = location;
  return required(
    await api.GET(collection(location), {
      params: { path: { org, workspace }, query: { scope } },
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
  const { org, workspace } = location;
  return required(
    await api.POST(collection(location), {
      params: { path: { org, workspace } },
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
  return required(
    await api.PATCH(`${base}/{connector}` as const, { params, body }),
  );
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
) {
  const { base, params } = target(location, id);
  return required(
    await api.POST(`${base}/{connector}/oauth/disconnect` as const, { params }),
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
