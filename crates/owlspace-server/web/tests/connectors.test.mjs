import assert from "node:assert/strict";
import { test } from "node:test";
import { fileURLToPath, URL, URLSearchParams } from "node:url";
import { createServer } from "vite";
import { connectorCapabilities } from "../src/api/capabilities.ts";
import {
  authorizeUrl,
  connectorActions,
  connectorScope,
  remoteCredentials,
} from "../src/api/connector-model.ts";
import { connectorsPath } from "../src/routes.ts";

const org = "00000000-0000-4000-8000-000000000010";
const workspace = "00000000-0000-4000-8000-000000000020";

test("connector tabs choose a single settings route and scope-specific write authority", () => {
  for (const scope of ["personal", "workspace", "organization"]) {
    assert.equal(connectorScope(scope), scope);
    const url = new URL(
      connectorsPath(
        "multi_organization",
        { organization_id: org },
        { workspace_id: workspace },
        scope,
      ),
      "https://owlspace.test",
    );
    assert.equal(url.pathname, `/${org}/${workspace}/settings/connectors`);
    assert.equal(new URLSearchParams(url.search).get("scope"), scope);
  }
  assert.equal(connectorScope("unknown"), "workspace");
  assert.equal(connectorScope(null), "workspace");
  const allowed = (
    role,
    effective_role,
    lifecycle = "active",
    suspended = false,
  ) =>
    connectorCapabilities({ role, suspended }, { effective_role, lifecycle });
  assert.deepEqual(allowed("viewer", "admin"), {
    personal: false,
    workspace: false,
    organization: false,
  });
  assert.deepEqual(allowed("member", "viewer"), {
    personal: true,
    workspace: false,
    organization: false,
  });
  assert.deepEqual(allowed("member", "member"), {
    personal: true,
    workspace: true,
    organization: false,
  });
  assert.deepEqual(allowed("admin", "member", "archived"), {
    personal: true,
    workspace: false,
    organization: true,
  });
  assert.deepEqual(allowed("admin", "admin", "active", true), {
    personal: false,
    workspace: false,
    organization: false,
  });
});

test("Composio reconnect follows a disconnect and OAuth redirects use HTTP(S)", () => {
  const pending = {
    driver_kind: "composio",
    enabled: true,
    status: "needs_auth",
    oauth_connected: false,
  };
  assert.deepEqual(connectorActions(pending, true), {
    connect: true,
    check: true,
    disconnect: true,
    refresh: false,
  });
  const connected = { ...pending, status: "ready", oauth_connected: true };
  assert.deepEqual(connectorActions(connected, true), {
    connect: false,
    check: false,
    disconnect: true,
    refresh: true,
  });
  assert.deepEqual(connectorActions(connected, false), {
    connect: false,
    check: false,
    disconnect: false,
    refresh: false,
  });
  assert.equal(
    authorizeUrl("https://example.test/authorize?state=fixture"),
    "https://example.test/authorize?state=fixture",
  );
  for (const value of [
    "javascript:alert(1)",
    "/relative",
    "https://user@example.test/",
  ])
    assert.throws(() => authorizeUrl(value));
});

test("OAuth advanced fields send only explicit replacements and omit empty scopes", () => {
  const fields = new globalThis.FormData();
  assert.equal(remoteCredentials("oauth2", fields, true, false), undefined);
  assert.throws(() => remoteCredentials("oauth2", fields, true, true));
  fields.set("issuer", " https://issuer.example.test ");
  fields.set("client_id", " fixture-id ");
  fields.set("method", "client_secret_post");
  assert.throws(() => remoteCredentials("oauth2", fields, true, true));
  fields.set("client_secret", "fixture-secret");
  assert.equal(remoteCredentials("oauth2", fields, false, true), undefined);
  assert.deepEqual(remoteCredentials("oauth2", fields, true, true), {
    oauth_client: {
      issuer: "https://issuer.example.test",
      client_id: "fixture-id",
      token_endpoint_auth_method: "client_secret_post",
      client_secret: "fixture-secret",
    },
  });
  fields.set("method", "none");
  fields.set("scopes", " read   write ");
  assert.deepEqual(remoteCredentials("oauth2", fields, true, true), {
    oauth_client: {
      issuer: "https://issuer.example.test",
      client_id: "fixture-id",
      token_endpoint_auth_method: "none",
      scopes: ["read", "write"],
    },
  });
});

test("connector Browser API scopes routes, fences writes, and distinguishes pending OAuth from failure", async (t) => {
  const globals = {
    document: { baseURI: "https://owlspace.test/" },
    location: { origin: "https://owlspace.test" },
    window: { addEventListener() {} },
    BroadcastChannel: undefined,
  };
  const saved = Object.getOwnPropertyDescriptors(globalThis);
  for (const [name, value] of Object.entries(globals)) {
    Object.defineProperty(globalThis, name, { configurable: true, value });
  }
  t.after(() => {
    for (const name of Object.keys(globals)) {
      if (saved[name]) Object.defineProperty(globalThis, name, saved[name]);
      else delete globalThis[name];
    }
  });
  const vite = await createServer({
    root: fileURLToPath(new URL("../", import.meta.url)),
    configFile: false,
    server: { middlewareMode: true, ws: false },
  });
  t.after(() => vite.close());
  const { api } = await vite.ssrLoadModule("/src/api/session.ts");
  const connectors = await vite.ssrLoadModule("/src/api/connectors.ts");
  const { refreshConnectorRow, snapshotConnectorConfirmation } =
    await vite.ssrLoadModule("/src/pages/Connectors.tsx");
  const requests = [];
  const reply = (data, status = 200, error) => ({
    data,
    response: new globalThis.Response(null, { status }),
    error,
  });
  let check = reply(undefined, 409, { code: "needs_auth" });
  let refreshError = { code: "needs_auth" };
  let currentConnector;
  for (const method of ["GET", "POST", "PATCH", "PUT", "DELETE"]) {
    t.mock.method(api, method, async (path, options) => {
      requests.push([method, path, options]);
      if (path.endsWith("/oauth/check")) return check;
      if (path.endsWith("/refresh")) {
        if (refreshError?.code === "needs_auth") {
          currentConnector = {
            ...currentConnector,
            status: "needs_auth",
            oauth_connected: false,
          };
        }
        return refreshError
          ? reply(undefined, 409, refreshError)
          : reply(currentConnector);
      }
      if (method === "DELETE" && path.endsWith("/{connector}")) {
        return options.params.query.expected_revision ===
          currentConnector.configuration_revision
          ? reply(undefined, 204)
          : reply(undefined, 409, { code: "stale_revision" });
      }
      if (
        method === "GET" &&
        path.endsWith("/connectors") &&
        currentConnector
      ) {
        return reply({ connectors: [currentConnector] });
      }
      if (path.endsWith("/oauth/start"))
        return reply({ authorization_url: "https://provider.test/authorize" });
      if (path.endsWith("/oauth/disconnect"))
        return reply({ oauth_connected: false });
      if (path.endsWith("/presets")) return reply([{ preset_key: "github" }]);
      if (path.endsWith("/toolkits"))
        return reply({ items: [], next_cursor: null });
      if (path.endsWith("/config"))
        return reply({ configured: true, revision: 8 });
      return reply({ items: [] });
    });
  }
  const browser = "/api/browser";
  const organizationPath = `${browser}/organizations/{org}/connectors`;
  const workspacePath = `${browser}/organizations/{org}/workspaces/{workspace}/connectors`;
  const signal = new globalThis.AbortController().signal;
  for (const scope of ["personal", "organization", "workspace"]) {
    assert.deepEqual(
      await connectors.listConnectors({ org, workspace, scope }, signal),
      { items: [] },
    );
    const [method, path, options] = requests.at(-1);
    assert.equal(method, "GET");
    assert.equal(
      path,
      scope === "workspace" ? workspacePath : organizationPath,
    );
    assert.deepEqual(options.params.query, { scope });
  }
  assert.deepEqual(await connectors.listPresets(signal), [
    { preset_key: "github" },
  ]);
  assert.ok((await connectors.composioConfig(org, signal)).configured);
  await connectors.setComposioKey(org, {
    api_key: "fixture-key",
    expected_revision: 7,
  });
  assert.deepEqual(requests.at(-1), [
    "PUT",
    `${organizationPath}/composio/config`,
    {
      params: { path: { org } },
      body: { api_key: "fixture-key", expected_revision: 7 },
    },
  ]);
  await connectors.deleteComposioKey(org, 8);
  assert.deepEqual(requests.at(-1)[2].params, {
    path: { org },
    query: { expected_revision: 8 },
  });
  assert.deepEqual(
    await connectors.composioToolkits(org, "linear", "page-2", signal),
    { items: [], next_cursor: null },
  );
  assert.deepEqual(requests.at(-1)[2].params.query, {
    search: "linear",
    cursor: "page-2",
    limit: 20,
  });
  const location = { org, workspace, scope: "workspace" };
  assert.equal(
    (await connectors.startConnectorOAuth(location, "id")).authorization_url,
    "https://provider.test/authorize",
  );
  assert.equal(requests.at(-1)[1], `${workspacePath}/{connector}/oauth/start`);
  assert.equal(await connectors.checkConnectorOAuth(location, "id"), null);
  check = reply(undefined, 409, { code: "conflict" });
  await assert.rejects(connectors.checkConnectorOAuth(location, "id"), {
    status: 409,
  });
  assert.deepEqual(await connectors.disconnectConnector(location, "id"), {
    oauth_connected: false,
  });
  assert.equal(requests.at(-1)[2].params.path.connector, "id");

  await t.test(
    "delete submits the revision and title captured when opening its confirmation",
    async () => {
      currentConnector = {
        id: "id",
        title: "Original title",
        configuration_revision: 8,
      };
      const confirmation = snapshotConnectorConfirmation(
        "delete",
        currentConnector,
      );
      const updated = {
        ...currentConnector,
        title: "Updated title",
        configuration_revision: 9,
      };
      currentConnector = updated;
      assert.deepEqual(confirmation, {
        kind: "delete",
        id: "id",
        title: "Original title",
        revision: 8,
      });
      await assert.rejects(
        connectors.deleteConnector(
          location,
          confirmation.id,
          confirmation.revision,
        ),
        { status: 409 },
      );
      assert.deepEqual(requests.at(-1), [
        "DELETE",
        `${workspacePath}/{connector}`,
        {
          params: {
            path: { org, workspace, connector: "id" },
            query: { expected_revision: 8 },
          },
        },
      ]);
    },
  );

  await t.test(
    "refresh after OAuth invalidation reloads the directory and reports authorization required",
    async () => {
      currentConnector = {
        id: "id",
        driver_kind: "remote_mcp",
        auth_kind: "oauth2",
        enabled: true,
        status: "ready",
        oauth_connected: true,
      };
      assert.equal(connectorActions(currentConnector, true).refresh, true);
      let row = currentConnector;
      const reload = async () => {
        row = (await connectors.listConnectors(location, signal)).connectors[0];
      };
      assert.equal(
        await refreshConnectorRow(location, row.id, reload),
        "connectors.refreshNeedsAuth",
      );
      assert.deepEqual(
        requests.slice(-2).map(([method, path]) => [method, path]),
        [
          ["POST", `${workspacePath}/{connector}/refresh`],
          ["GET", workspacePath],
        ],
      );
      assert.equal(row.status, "needs_auth");
      assert.equal(connectorActions(row, true).connect, true);
      assert.equal(connectorActions(row, true).refresh, false);
      refreshError = { code: "conflict" };
      await assert.rejects(refreshConnectorRow(location, row.id, reload), {
        status: 409,
      });
      assert.equal(requests.at(-1)[0], "POST");
      refreshError = undefined;
      assert.equal(
        await refreshConnectorRow(location, row.id, reload),
        undefined,
      );
      assert.equal(requests.at(-1)[0], "GET");
    },
  );
});
