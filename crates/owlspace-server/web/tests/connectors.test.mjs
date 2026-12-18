import assert from "node:assert/strict";
import { test } from "node:test";
import { fileURLToPath, URL } from "node:url";
import { createServer } from "vite";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { MemoryRouter } from "react-router";
import { connectorCapabilities } from "../src/api/capabilities.ts";
import {
  authorizeUrl,
  connectorActions,
  connectorScope,
  connectorSlug,
  validConnectorSlug,
  remoteCredentials,
} from "../src/api/connector-model.ts";
import { connectorsPath } from "../src/routes.ts";

const org = "00000000-0000-4000-8000-000000000010";
const workspace = "00000000-0000-4000-8000-000000000020";

test("connector scopes own distinct settings routes and write authority", () => {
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
    assert.equal(
      url.pathname,
      {
        personal: `/account/${org}/connectors`,
        workspace: `/${org}/${workspace}/settings/connectors`,
        organization: `/organization/${org}/settings/connectors`,
      }[scope],
    );
    assert.equal(url.search, "");
  }
  assert.equal(
    connectorsPath(
      "single_organization",
      { organization_id: org },
      undefined,
      "personal",
    ),
    "/account/connectors",
  );
  assert.equal(
    connectorsPath(
      "single_organization",
      { organization_id: org },
      undefined,
      "workspace",
    ),
    undefined,
  );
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

test("Composio distinguishes new, pending, connected and missing credentials", () => {
  const unused = {
    auth_kind: "composio_oauth",
    driver_kind: "composio",
    enabled: true,
    status: "needs_auth",
    oauth_connected: false,
    has_secret: false,
  };
  const pending = { ...unused, has_secret: true };
  const connected = { ...pending, status: "ready", oauth_connected: true };
  assert.deepEqual(connectorActions(unused, true, true), {
    connect: true,
    check: false,
    disconnect: false,
    refresh: false,
    status: "notConnected",
  });
  assert.deepEqual(connectorActions(pending, true, true), {
    connect: true,
    check: true,
    disconnect: true,
    refresh: false,
    status: "pending",
  });
  assert.deepEqual(connectorActions(connected, true, true), {
    connect: false,
    check: false,
    disconnect: true,
    refresh: true,
    status: "connected",
  });
  assert.deepEqual(connectorActions(connected, false, true), {
    connect: false,
    check: false,
    disconnect: false,
    refresh: false,
    status: "connected",
  });
  for (const configured of [false, undefined]) {
    assert.deepEqual(connectorActions(pending, true, configured), {
      connect: false,
      check: false,
      disconnect: false,
      refresh: false,
      status: configured === false ? "missingKey" : undefined,
    });
  }
});

test("a connected Composio binding does not replace the catalog error badge", () => {
  const failed = {
    driver_kind: "composio",
    auth_kind: "composio_oauth",
    status: "error",
    enabled: true,
    has_secret: true,
    oauth_connected: true,
  };
  const actions = connectorActions(failed, true, true);
  assert.equal(actions.status, undefined);
  assert.equal(actions.refresh, true);
  assert.equal(actions.disconnect, true);
});

test("connector slug validation follows the ASCII segment contract", () => {
  for (const slug of ["one", "a0-b1-c2", "a".repeat(64)])
    assert.equal(validConnectorSlug(slug), true);
  for (const slug of [
    "",
    "-a",
    "a-",
    "a--b",
    "a_b",
    "A",
    "测试",
    "a\n",
    "a".repeat(65),
  ]) {
    assert.equal(validConnectorSlug(slug), false, slug);
  }
  assert.equal(connectorSlug("  Hello, World  "), "hello-world");
  assert.equal(connectorSlug("你好世界"), "");
});

test("OAuth redirect URLs are absolute HTTP(S) without credentials", () => {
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
  const {
    disconnectConfirmationCurrent,
    refreshConnectorRow,
    snapshotConnectorConfirmation,
  } = await vite.ssrLoadModule("/src/pages/Connectors.tsx");
  const { reviewConnectorRevision } = await vite.ssrLoadModule(
    "/src/pages/connectors/RevisionReview.tsx",
  );
  const { connectorFormDefaults, connectorFormValues } =
    await vite.ssrLoadModule("/src/pages/connectors/ConnectorEditor.tsx");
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
      if (method === "PATCH" && path.endsWith("/{connector}")) {
        return options.body.expected_revision ===
          currentConnector.configuration_revision
          ? reply({ ...currentConnector, ...options.body })
          : reply(undefined, 409, { code: "revision_conflict" });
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
        return reply({
          authorization_url: "https://provider.test/authorize",
          expires_at: "2026-02-01T12:00:00Z",
        });
      if (path.endsWith("/oauth/disconnect")) {
        return currentConnector &&
          options.params.query.expected_revision !==
            currentConnector.configuration_revision
          ? reply(undefined, 409, { code: "revision_conflict" })
          : reply({ oauth_connected: false });
      }
      if (path.endsWith("/presets")) return reply([{ key: "github" }]);
      if (path.endsWith("/toolkits"))
        return reply({ items: [], next_cursor: null });
      if (path.endsWith("/config"))
        return reply({ configured: true, configuration_revision: 8 });
      return reply({ connectors: [] });
    });
  }
  const browser = "/api/browser";
  const organizationPath = `${browser}/organizations/{org}/connectors`;
  const workspacePath = `${browser}/organizations/{org}/workspaces/{workspace}/connectors`;
  const signal = new globalThis.AbortController().signal;
  for (const scope of ["personal", "organization", "workspace"]) {
    assert.deepEqual(
      await connectors.listConnectors({ org, workspace, scope }, signal),
      { connectors: [] },
    );
    const [method, path, options] = requests.at(-1);
    assert.equal(method, "GET");
    assert.equal(
      path,
      scope === "workspace" ? workspacePath : organizationPath,
    );
    assert.deepEqual(options.params.query, { scope });
  }
  assert.deepEqual(await connectors.listPresets(signal), [{ key: "github" }]);
  assert.deepEqual(await connectors.composioConfig(org, signal), {
    configured: true,
    configuration_revision: 8,
  });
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
  assert.deepEqual(await connectors.disconnectConnector(location, "id", 9), {
    oauth_connected: false,
  });
  assert.equal(requests.at(-1)[2].params.path.connector, "id");
  assert.deepEqual(requests.at(-1)[2].params.query, { expected_revision: 9 });

  await t.test(
    "disconnect rejects the old confirmation and sends the new revision only after re-confirming",
    async () => {
      const original = {
        id: "id",
        title: "Original",
        configuration_revision: 9,
      };
      const snapshot = snapshotConnectorConfirmation("disconnect", original);
      currentConnector = {
        ...original,
        title: "Changed",
        configuration_revision: 10,
      };
      await assert.rejects(
        connectors.disconnectConnector(
          location,
          snapshot.id,
          snapshot.revision,
        ),
        { status: 409 },
      );
      assert.deepEqual(requests.at(-1)[2].params.query, {
        expected_revision: 9,
      });
      const {
        connectors: [latest],
      } = await connectors.listConnectors(location, signal);
      assert.equal(
        disconnectConfirmationCurrent(snapshot, latest, true),
        false,
      );
      const confirmed = snapshotConnectorConfirmation("disconnect", latest);
      assert.equal(
        disconnectConfirmationCurrent(confirmed, latest, true),
        true,
      );
      await connectors.disconnectConnector(
        location,
        confirmed.id,
        confirmed.revision,
      );
      assert.deepEqual(requests.at(-1)[2].params.query, {
        expected_revision: 10,
      });
      currentConnector = undefined;
    },
  );

  await t.test(
    "delete requires a new explicit confirmation after a stale revision",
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
      const disconnect = snapshotConnectorConfirmation(
        "disconnect",
        currentConnector,
      );
      assert.equal(
        disconnectConfirmationCurrent(disconnect, currentConnector, true),
        true,
      );
      assert.equal(
        disconnectConfirmationCurrent(disconnect, currentConnector, false),
        false,
      );
      assert.equal(
        disconnectConfirmationCurrent(disconnect, updated, true),
        false,
      );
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
      let draft = reviewConnectorRevision(
        {
          base: {
            title: confirmation.title,
            configuration_revision: confirmation.revision,
          },
        },
        { kind: "reject" },
      );
      assert.ok(draft.review);
      assert.equal(reviewConnectorRevision(draft, { kind: "accept" }), draft);
      const refreshed = (await connectors.listConnectors(location, signal))
        .connectors[0];
      draft = reviewConnectorRevision(draft, {
        kind: "reloaded",
        latest: refreshed,
      });
      assert.equal(draft.base.configuration_revision, 8);
      assert.equal(draft.review.latest.configuration_revision, 9);
      assert.equal(requests.at(-1)[0], "GET");
      draft = reviewConnectorRevision(draft, { kind: "accept" });
      assert.equal(draft.review, undefined);
      assert.equal(draft.base.title, "Updated title");
      assert.equal(requests.at(-1)[0], "GET");
      await connectors.deleteConnector(
        location,
        confirmation.id,
        draft.base.configuration_revision,
      );
      assert.equal(requests.at(-1)[2].params.query.expected_revision, 9);
    },
  );

  await t.test(
    "accepting a newer revision rebuilds the patch without restoring old authentication or enabled state",
    async () => {
      const original = {
        id: "id",
        title: "Original",
        slug: "original",
        description: "Original description",
        endpoint_url: "https://original.test/mcp",
        driver_kind: "remote_mcp",
        auth_kind: "none",
        enabled: true,
        configuration_revision: 8,
      };
      currentConnector = {
        ...original,
        title: "Server title",
        slug: "server-slug",
        description: "Server description",
        endpoint_url: "https://new.test/mcp",
        auth_kind: "bearer",
        enabled: false,
        has_secret: true,
        configuration_revision: 9,
      };
      const applyTitle = async (accepted, title) => {
        const defaults = connectorFormDefaults(accepted);
        const fields = new globalThis.FormData();
        fields.set("slug", defaults.slug);
        fields.set("description", defaults.description);
        if (defaults.enabled) fields.set("enabled", "on");
        const { shared, remote } = connectorFormValues(fields, {
          ...defaults,
          title,
          composio: false,
          replaceCredentials: false,
          staticClient: false,
        });
        return connectors.updateConnector(location, accepted.id, {
          ...shared,
          ...remote,
          expected_revision: accepted.configuration_revision,
        });
      };
      const editedTitle = "User title";
      await assert.rejects(applyTitle(original, editedTitle), { status: 409 });
      assert.equal(requests.at(-1)[2].body.enabled, true);
      assert.equal(requests.at(-1)[2].body.auth_kind, "none");
      let draft = reviewConnectorRevision(
        { base: original },
        { kind: "reject" },
      );
      draft = reviewConnectorRevision(draft, {
        kind: "reloaded",
        latest: (await connectors.listConnectors(location, signal))
          .connectors[0],
      });
      assert.equal(draft.base.configuration_revision, 8);
      draft = reviewConnectorRevision(draft, { kind: "accept" });
      assert.equal(requests.at(-1)[0], "GET");
      assert.equal(connectorFormDefaults(draft.base).title, "Server title");
      // The user explicitly reapplies only the title after reviewing the newer configuration.
      await applyTitle(draft.base, editedTitle);
      assert.deepEqual(requests.at(-1)[2].body, {
        title: editedTitle,
        slug: "server-slug",
        description: "Server description",
        enabled: false,
        endpoint_url: "https://new.test/mcp",
        auth_kind: "bearer",
        credentials: null,
        expected_revision: 9,
      });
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

test("one OAuth redirect owner blocks a competing start and discards stale, exited, or invalid leases", async (t) => {
  const vite = await createServer({
    root: fileURLToPath(new URL("../", import.meta.url)),
    configFile: false,
    server: { middlewareMode: true, ws: false },
  });
  t.after(() => vite.close());
  const { createConnectorActionOwner, redirectConnectorOAuth } =
    await vite.ssrLoadModule("/src/pages/connectors/redirect-owner.ts");
  const busyChanged = t.mock.fn();
  const owner = createConnectorActionOwner(busyChanged);
  const redirect = t.mock.fn();
  const expires_at = "2030-01-01T12:10:00Z";
  const response = {
    authorization_url: "https://provider.test/authorize",
    expires_at,
  };
  let revision = 8;
  let proofValid = true;
  const attempt = (start) =>
    owner.run((owns) =>
      redirectConnectorOAuth({
        owns,
        matches: () => revision === 8,
        prove: () => {
          if (!proofValid)
            throw new globalThis.DOMException("scope changed", "AbortError");
        },
        start,
        redirect,
      }),
    );
  const runDeferred = () => {
    const result = Promise.withResolvers();
    return { result, ownerRun: attempt(() => result.promise) };
  };
  let { result, ownerRun } = runDeferred();
  assert.equal(owner.busy(), true);
  const competing = t.mock.fn();
  await attempt(competing);
  assert.equal(competing.mock.callCount(), 0);
  revision = 9;
  result.resolve(response);
  await ownerRun;
  assert.equal(redirect.mock.callCount(), 0);
  assert.equal(owner.busy(), false);

  revision = 8;
  ({ result, ownerRun } = runDeferred());
  proofValid = false;
  result.resolve(response);
  await assert.rejects(ownerRun, { name: "AbortError" });
  assert.equal(redirect.mock.callCount(), 0);
  assert.equal(owner.busy(), false);

  proofValid = true;
  ({ result, ownerRun } = runDeferred());
  owner.cancel();
  const replacement = runDeferred();
  result.resolve(response);
  await ownerRun;
  assert.equal(owner.busy(), true);
  assert.equal(redirect.mock.callCount(), 0);
  replacement.result.resolve(response);
  await replacement.ownerRun;
  assert.deepEqual(redirect.mock.calls[0].arguments, [
    response.authorization_url,
    expires_at,
  ]);
  await attempt(competing);
  assert.equal(competing.mock.callCount(), 0);
  owner.cancel();
  await assert.rejects(
    attempt(async () => {
      throw Error("offline");
    }),
    /offline/,
  );
  assert.equal(owner.busy(), false);
  assert.equal(busyChanged.mock.calls.at(-1).arguments[0], false);
});

test("Composio OAuth accepts only the successful start's pending revision transition", async (t) => {
  const vite = await createServer({
    root: fileURLToPath(new URL("../", import.meta.url)),
    configFile: false,
    server: { middlewareMode: true, ws: false },
  });
  t.after(() => vite.close());
  const { matchesConnectorOAuthTarget, redirectConnectorOAuth } =
    await vite.ssrLoadModule("/src/pages/connectors/redirect-owner.ts");
  const original = {
    id: "composio",
    organization_id: org,
    workspace_id: workspace,
    scope: "workspace",
    driver_kind: "composio",
    auth_kind: "composio_oauth",
    enabled: true,
    composio_toolkit_slug: "linear",
    title: "Linear",
    slug: "linear",
    description: "Linear tools",
    endpoint_url: "https://composio.test/linear",
    configuration_revision: 8,
    status: "needs_auth",
    has_secret: false,
    oauth_connected: false,
    tool_count: 0,
    last_error: null,
    catalog_refreshed_at: null,
  };
  const pending = { ...original, configuration_revision: 9, has_secret: true };
  assert.equal(matchesConnectorOAuthTarget(original, pending, "before"), false);
  const sameRevision = { ...original };
  const cases = [
    [sameRevision, true],
    [pending, true],
    [{ ...pending, id: "another-connector" }, false],
    [{ ...pending, has_secret: false }, false],
    [{ ...pending, oauth_connected: true }, false],
    [{ ...pending, enabled: false }, false],
    [{ ...pending, title: "a competing edit while pending" }, false],
    [{ ...pending, endpoint_url: "https://wrong.test" }, false],
    [{ ...pending, configuration_revision: 10 }, false],
    [{ ...pending, status: "error" }, false],
  ];
  assert.equal(
    matchesConnectorOAuthTarget(
      { ...original, driver_kind: "remote_mcp" },
      { ...pending, driver_kind: "remote_mcp" },
      "after",
    ),
    false,
  );
  for (const [next, shouldRedirect] of cases) {
    let latest = original;
    const body = Promise.withResolvers();
    const redirect = t.mock.fn();
    const start = t.mock.fn(() => body.promise);
    const active = redirectConnectorOAuth({
      owns: () => true,
      matches: (phase) => matchesConnectorOAuthTarget(original, latest, phase),
      prove: () => {},
      start,
      redirect,
    });
    assert.equal(start.mock.callCount(), 1);
    latest = next;
    body.resolve({
      authorization_url: "https://provider.test/authorize",
      expires_at: "2030-01-01T12:10:00Z",
    });
    assert.equal(Boolean(await active), shouldRedirect);
    assert.equal(redirect.mock.callCount(), Number(shouldRedirect));
  }
});

test("OAuthNotice binds the stored return to the initiating account and current access", async (t) => {
  const storage = new Map();
  const globals = {
    document: { baseURI: "https://owlspace.test/" },
    location: { origin: "https://owlspace.test" },
    window: { addEventListener() {} },
    BroadcastChannel: undefined,
    sessionStorage: {
      getItem: (key) => storage.get(key) ?? null,
      setItem: (key, value) => storage.set(key, value),
      removeItem: (key) => storage.delete(key),
    },
  };
  for (const [name, value] of Object.entries(globals)) {
    const original = Object.getOwnPropertyDescriptor(globalThis, name);
    Object.defineProperty(globalThis, name, { configurable: true, value });
    t.after(() =>
      original
        ? Object.defineProperty(globalThis, name, original)
        : delete globalThis[name],
    );
  }
  const vite = await createServer({
    root: fileURLToPath(new URL("../", import.meta.url)),
    configFile: false,
    server: { middlewareMode: true, ws: false },
  });
  t.after(() => vite.close());
  const { clearIdentity } = await vite.ssrLoadModule("/src/api/session.ts");
  const {
    ConnectorOAuthNotice,
    rememberConnectorReturn,
    readConnectorNotice,
    connectorNoticeTarget,
  } = await vite.ssrLoadModule("/src/pages/connectors/OAuthNotice.tsx");
  const expires = Date.now() + 60_000;
  const expiresAt = new Date(expires).toISOString();
  const available = [
    {
      organization_id: org,
      workspaces: [
        { workspace_id: workspace, is_default: true, lifecycle: "active" },
      ],
    },
  ];
  const render = (account, organizations = available, status = "connected") =>
    renderToStaticMarkup(
      createElement(
        MemoryRouter,
        {
          initialEntries: [`/account?oauth=${status}`],
        },
        createElement(ConnectorOAuthNotice, {
          account,
          organizations,
          tenancy: "multi_organization",
        }),
      ),
    );
  rememberConnectorReturn(
    "alex",
    { org, workspace, scope: "organization", token: "not stored" },
    expiresAt,
  );
  assert.deepEqual(JSON.parse([...storage.values()][0]), {
    account: "alex",
    org,
    workspace,
    scope: "organization",
    expires_at: expires,
  });
  assert.match(render("robin"), /role="status"/);
  assert.doesNotMatch(render("robin"), /href=/);
  assert.deepEqual(readConnectorNotice("connected", "alex", expires), {
    oauth: "connected",
    source: null,
  });
  assert.ok(
    render("alex").includes(`/organization/${org}/settings/connectors`),
  );
  const { source } = readConnectorNotice("connected", "alex");
  assert.equal(
    connectorNoticeTarget(
      source,
      [{ ...available[0], workspaces: [] }],
      "multi_organization",
    ),
    undefined,
  );
  assert.match(
    render("alex", [{ ...available[0], workspaces: [] }]),
    /role="status"/,
  );
  assert.doesNotMatch(render("alex", []), /href=/);
  assert.equal(
    connectorNoticeTarget(
      source,
      [{ ...available[0], organization_id: "another-organization" }],
      "multi_organization",
    ),
    undefined,
  );
  for (const scope of ["personal", "organization"]) {
    rememberConnectorReturn("alex", { org, scope }, expiresAt);
    assert.deepEqual(JSON.parse([...storage.values()][0]), {
      account: "alex",
      org,
      scope,
      expires_at: expires,
    });
    assert.ok(
      render("alex", [{ ...available[0], workspaces: [] }]).includes(
        connectorsPath("multi_organization", available[0], undefined, scope),
      ),
    );
  }
  rememberConnectorReturn(
    "alex",
    { org, workspace, scope: "workspace" },
    expiresAt,
  );
  assert.ok(
    render("alex").includes(`/${org}/${workspace}/settings/connectors`),
  );
  assert.doesNotMatch(
    render("alex", [
      {
        ...available[0],
        workspaces: [{ workspace_id: workspace, lifecycle: "deleted" }],
      },
    ]),
    /href=/,
  );
  rememberConnectorReturn(
    "alex",
    { org, scope: "organization" },
    new Date(0).toISOString(),
  );
  assert.match(render("alex"), /role="status"/);
  assert.doesNotMatch(render("alex"), /href=/);
  clearIdentity(false);
  assert.equal(storage.size, 0);
  assert.equal(readConnectorNotice("error", "robin").source, null);
  assert.match(render("robin", [], "error"), /role="status"/);
});
