import { contextQueryKey } from "../src/api/agent-context-model.ts";
import { accountKey, orgKey, workspaceKey } from "../src/api/query-keys.ts";
import assert from "node:assert/strict";
import { test } from "node:test";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { MemoryRouter } from "react-router";
import {
  InfiniteQueryObserver,
  QueryClient,
  QueryClientProvider,
  QueryObserver,
} from "@tanstack/react-query";
import { fileURLToPath, URL } from "node:url";
import { createServer } from "vite";
import {
  canReadCloudBinding,
  cloudAgentCapabilities,
  workspaceCapabilities,
} from "../src/api/capabilities.ts";
import {
  clearRuntimeAuthorityCache,
  organizationCloudQueries,
  authorityChanges,
  queryAuthorityScope,
  workspaceCandidates,
} from "../src/api/runtime-authority.ts";

const space = {
  workspace_id: "studio",
  effective_role: "admin",
  lifecycle: "active",
};
const organization = {
  organization_id: "design",
  suspended: false,
  role: "admin",
  workspaces: [space],
};
const administrator = { account_id: "alex", organizations: [organization] };

async function applicationModules(t, extra = {}) {
  // Load the app's TSX modules in Node without starting an HTTP listener or a browser.
  const globals = {
    document: { baseURI: "https://owlspace.test/" },
    location: { origin: "https://owlspace.test" },
    window: { addEventListener() {} },
    BroadcastChannel: undefined,
    ...extra,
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
  return vite;
}

test("Org admin demotion cancels stale Runtime queries and disables binding reads for a Member without the Machine", async (t) => {
  const member = {
    ...administrator,
    organizations: [
      {
        ...organization,
        role: "member",
        workspaces: [{ ...space, effective_role: "member" }],
      },
    ],
  };
  const vite = await applicationModules(t);
  const { cloudBindingOptions } = await vite.ssrLoadModule("/src/api/fleet.ts");
  const { cloudConnectionsOptions } =
    await vite.ssrLoadModule("/src/api/fleet.ts");
  const { catalogOptions } = await vite.ssrLoadModule(
    "/src/pages/cloud/Catalog.tsx",
  );
  const { machineBindingOptions } =
    await vite.ssrLoadModule("/src/api/fleet.ts");
  const { workspaceMachineOptions } =
    await vite.ssrLoadModule("/src/api/fleet.ts");
  const { hookKey } = await vite.ssrLoadModule("/src/pages/webhooks/model.ts");
  const { cardsOptions } = await vite.ssrLoadModule("/src/api/boards.ts");
  const { api } = await vite.ssrLoadModule("/src/api/session.ts");
  const scope = { org: "design", workspace: "studio" };
  const binding = cloudBindingOptions(scope, "machine", "agent");
  const privateQueries = [
    binding,
    cloudConnectionsOptions(scope.org),
    catalogOptions({ org: scope.org, machine_id: "machine" }),
    workspaceMachineOptions(scope),
    machineBindingOptions({ ...scope, machine: "machine" }),
    { queryKey: workspaceKey(scope, "workspace-groups", "list") },
    { queryKey: orgKey(scope.org, "org-members", "list") },
    { queryKey: hookKey({ org: scope.org }, "list") },
  ];
  const publicKey = cardsOptions(scope).queryKey;
  const client = new QueryClient();
  for (const { queryKey } of privateQueries) {
    client.setQueryData(queryKey, { remote_agent_id: "admin-only" });
  }
  client.setQueryData(publicKey, ["card"]);
  let canceled = false;
  const get = t.mock.method(
    api,
    "GET",
    (_route, { signal }) =>
      new Promise((_, reject) => {
        signal.addEventListener("abort", () => {
          canceled = true;
          reject(signal.reason);
        });
      }),
  );
  const before = workspaceCapabilities(organization, space);
  const observer = new QueryObserver(client, {
    ...binding,
    enabled: canReadCloudBinding(before.organizationAdmin, false),
  });
  const stop = observer.subscribe(() => {});
  try {
    assert.equal(get.mock.callCount(), 1);
    const changes = authorityChanges(administrator, member);
    assert.ok(changes.length);
    clearRuntimeAuthorityCache(client, changes);
    const after = workspaceCapabilities(
      member.organizations[0],
      member.organizations[0].workspaces[0],
    );
    const canReadBinding = canReadCloudBinding(after.organizationAdmin, false);
    const known = canReadBinding && !!client.getQueryData(binding.queryKey);
    assert.equal(canReadBinding, false);
    assert.equal(known, false);
    observer.setOptions({
      ...binding,
      enabled: canReadBinding,
      refetchOnWindowFocus: "always",
    });
    client.getQueryCache().onFocus();
    await Promise.resolve();
    assert.equal(get.mock.callCount(), 1);
    assert.equal(canceled, true);
    for (const { queryKey } of privateQueries)
      assert.equal(client.getQueryData(queryKey), undefined);
    assert.deepEqual(client.getQueryData(publicKey), ["card"]);
  } finally {
    stop();
    client.clear();
  }
});

test("authority change detection ignores display metadata and ordering, but tracks lifecycle and workspace access", () => {
  const lab = { ...space, workspace_id: "lab" };
  const other = { ...organization, organization_id: "other" };
  const before = {
    ...administrator,
    organizations: [{ ...organization, workspaces: [space, lab] }, other],
  };
  const reordered = {
    ...administrator,
    display_name: "Alex",
    organizations: [
      other,
      { ...organization, name: "Design", workspaces: [lab, space] },
    ],
  };
  assert.deepEqual(authorityChanges(before, reordered), []);
  for (const changed of [
    { ...space, lifecycle: "archived" },
    { ...space, effective_role: "viewer" },
  ]) {
    const after = {
      ...administrator,
      organizations: [{ ...organization, workspaces: [changed] }],
    };
    assert.deepEqual(authorityChanges(administrator, after), [
      { org: "design", workspace: "studio" },
    ]);
  }
  const orgMember = { role: "member", suspended: false };
  const archived = { ...space, lifecycle: "archived" };
  assert.equal(canReadCloudBinding(false, true), true);
  assert.deepEqual(cloudAgentCapabilities(orgMember, archived, true), {
    canWrite: false,
    canCleanup: true,
    canUnbind: true,
  });
});

test("Agents offers local setup only after the caller's sources resolve and the workspace is writable", async (t) => {
  const vite = await applicationModules(t);
  const { AgentsPage } = await vite.ssrLoadModule("/src/pages/Fleet.tsx");
  const { WorkspaceProjection } = await vite.ssrLoadModule(
    "/src/shell/WorkspaceProjection.ts",
  );
  const { cloudConnectionsOptions } =
    await vite.ssrLoadModule("/src/api/fleet.ts");
  const client = new QueryClient();
  t.after(() => client.clear());
  const render = (org, workspace, people = { fleet: [] }, search = "") =>
    renderToStaticMarkup(
      createElement(
        QueryClientProvider,
        { client },
        createElement(
          MemoryRouter,
          { initialEntries: ["/studio/agents" + search] },
          createElement(
            WorkspaceProjection,
            { value: { people } },
            createElement(AgentsPage, {
              account: "alex",
              tenancy: "single_organization",
              org,
              workspace,
            }),
          ),
        ),
      ),
    );
  const member = { ...organization, role: "member" };
  const setup = /Choose or enroll a machine/;
  const attached = (own = true, active = true) => ({
    fleet: [
      {
        machine: {
          kind: "local_daemon",
          machine_id: "local",
          name: "Studio",
          owned_by_me: own,
          credential_active: active,
        },
        agents: [],
      },
    ],
  });
  const sourceHint = /Choose where your Agent will run/;
  const waiting = render(organization, space, attached());
  assert.doesNotMatch(waiting, sourceHint);
  assert.doesNotMatch(waiting, /Attach a machine you own|Choose or enroll/);
  const pending = render(organization, space);
  assert.match(pending, /Loading Agents/);
  assert.doesNotMatch(pending, setup);
  const available = render(member, { ...space, effective_role: "member" });
  assert.match(available, /No machines available/);
  assert.match(available, setup);
  assert.match(available, /machines\?workspace=studio&amp;return=agents/);
  client.setQueryData(cloudConnectionsOptions("design").queryKey, []);
  const ready = render(organization, space, attached());
  assert.match(ready, sourceHint);
  assert.match(ready, /Add Agent/);
  for (const people of [attached(false), attached(true, false)]) {
    const unavailable = render(organization, space, people);
    assert.match(unavailable, /Attach a machine you own/);
    assert.match(unavailable, setup);
    assert.equal(
      unavailable.match(/machines\?workspace=studio&amp;return=agents/g)
        ?.length,
      1,
    );
    assert.doesNotMatch(unavailable, /Add Agent|Attach machine/);
  }
  const filtered = render(
    organization,
    space,
    attached(false),
    "?machine=local",
  );
  assert.match(filtered, /Attach machine.*Clear filter/);
  assert.doesNotMatch(filtered, setup);
  const viewer = render(
    organization,
    { ...space, effective_role: "viewer" },
    attached(false),
  );
  assert.doesNotMatch(
    viewer,
    /Add Agent|Choose or enroll|Attach a machine you own/,
  );
  assert.doesNotMatch(
    render(organization, { ...space, effective_role: "viewer" }, attached()),
    sourceHint,
  );
  assert.match(render(organization, space), /No machines attached/);
  assert.match(render(organization, space), setup);
  for (const readOnly of [
    render(organization, { ...space, effective_role: "viewer" }),
    render(organization, { ...space, lifecycle: "archived" }),
    render({ ...organization, suspended: true }, space),
  ]) {
    assert.match(readOnly, /View machines/);
    assert.doesNotMatch(readOnly, /Choose or enroll|Attach a local machine/);
  }
  const failed = render(member, space, {
    fleet: [],
    fleetError: new Error("Unavailable"),
  });
  assert.match(failed, /Retry/);
  assert.doesNotMatch(failed, setup);
});

test("Cloud Org query is never constructed or mounted after admin demotion", async () => {
  const client = new QueryClient();
  let prepared = 0;
  const mount = (role) =>
    organizationCloudQueries(
      workspaceCapabilities({ ...organization, role }, space).organizationAdmin,
      () => {
        prepared += 1;
        return {
          queryKey: orgKey("design", "cloud-connections", "list"),
          queryFn: async () => ["private-config"],
        };
      },
    );
  for (const role of ["member", "viewer"]) assert.deepEqual(mount(role), []);
  assert.equal(prepared, 0);
  const [admin] = mount("admin");
  assert.deepEqual(await client.fetchQuery(admin), ["private-config"]);
  clearRuntimeAuthorityCache(client, [{ org: "design" }]);
  assert.deepEqual(mount("member"), []);
  assert.equal(prepared, 1);
  assert.equal(client.getQueryData(admin.queryKey), undefined);
});

test("fixed-org Owner demotion and removal evict both account directories and cancel their reads", async () => {
  const owner = { ...organization, role: "owner" };
  const other = { ...organization, organization_id: "other", role: "owner" };
  const before = { ...administrator, organizations: [owner, other] };
  for (const remaining of [[organization, other], [other]]) {
    const client = new QueryClient();
    const keys = ["active", "disabled"].map((status) =>
      orgKey(owner.organization_id, "account-directory", "list", { status }),
    );
    const unrelated = orgKey(
      other.organization_id,
      "account-directory",
      "list",
      {
        status: "active",
      },
    );
    const setup = accountKey("setup", "status");
    const snapshot = {
      pages: [{ items: ["directory entry"] }],
      pageParams: [""],
    };
    for (const key of [...keys, unrelated]) client.setQueryData(key, snapshot);
    client.setQueryData(setup, true);

    const nextPage = Promise.withResolvers();
    const signals = [];
    const requests = keys.map((queryKey) =>
      assert.rejects(
        client.fetchQuery({
          queryKey,
          queryFn: ({ signal }) => {
            signals.push(signal);
            return nextPage.promise;
          },
        }),
        { name: "Error", message: "CancelledError" },
      ),
    );
    try {
      assert.equal(signals.length, 2);
      clearRuntimeAuthorityCache(
        client,
        authorityChanges(before, { ...before, organizations: remaining }),
      );
      assert.ok(signals.every((signal) => signal.aborted));
      nextPage.resolve({ pages: ["late reply"], pageParams: [""] });
      await Promise.all(requests);
      for (const key of keys)
        assert.equal(client.getQueryState(key), undefined);
      assert.equal(client.getQueryData(unrelated), snapshot);
      assert.equal(client.getQueryData(setup), true);
    } finally {
      client.clear();
      await Promise.allSettled(requests);
    }
  }
});

test("an Org Admin demoted to Member cannot see the old organization roster in a Workspace Admin picker", () => {
  const orgMember = { ...organization, role: "member" };
  const after = { ...administrator, organizations: [orgMember] };
  const client = new QueryClient();
  const path = { org: "design", workspace: "studio" };
  const managedKeys = [
    orgKey("design", "org-members", "list"),
    workspaceKey(path, "workspace-members", "list"),
    orgKey(path.org, "invites", "list"),
    workspaceKey(path, "invites", "list"),
  ];
  const unrelated = orgKey("other", "org-members", "list");
  const people = [
    { account_id: "studio-person" },
    { account_id: "outside-studio" },
  ];
  for (const key of [...managedKeys, unrelated])
    client.setQueryData(key, people);
  clearRuntimeAuthorityCache(client, authorityChanges(administrator, after));
  for (const key of managedKeys)
    assert.equal(client.getQueryData(key), undefined);
  assert.equal(client.getQueryData(unrelated), people);
  const grants = workspaceCapabilities(orgMember, space);
  assert.equal(grants.organizationAdmin, false);
  assert.equal(grants.workspaceAdmin, true);
  // A disabled observer can still report its last result on the first render.
  assert.deepEqual(
    workspaceCandidates(
      grants.organizationAdmin,
      people,
      [people[0]],
      new Set(),
      "alex",
    ),
    [people[0]],
  );
  client.clear();
});

test("session changes keep unrelated workbench identity and credential responses, but fence old scoped requests", async (t) => {
  const lab = { ...space, workspace_id: "lab" };
  const auth = {
    ...administrator,
    csrf_token: "token",
    organizations: [{ ...organization, workspaces: [space, lab] }],
  };
  let authResponse = auth;
  let finishIssue;
  let finishOldRead;
  let sent = 0;
  const issueSent = Promise.withResolvers();
  const readSent = Promise.withResolvers();
  const vite = await applicationModules(t, {
    fetch: async (request) => {
      const url = new URL(request.url);
      if (url.pathname.endsWith("/auth/session"))
        return authResponse
          ? globalThis.Response.json(authResponse)
          : new globalThis.Response(null, { status: 401 });
      if (url.pathname.endsWith("/pats"))
        return new Promise((resolve) => {
          finishIssue = resolve;
          issueSent.resolve();
        });
      if (url.pathname.endsWith("/instructions"))
        return new Promise((resolve) => {
          finishOldRead = resolve;
          readSent.resolve();
        });
      sent++;
      return new globalThis.Response(null, { status: 403 });
    },
  });
  const {
    api,
    queryClient,
    revalidateSession,
    identityEpoch,
    authorityGeneration,
    sessionProof,
    clearIdentity,
  } = await vite.ssrLoadModule("/src/api/session.ts");
  await revalidateSession();
  const initial = identityEpoch();
  const generation = authorityGeneration();
  const studioPath = { org: "design", workspace: "studio" };
  const labPath = { org: "design", workspace: "lab" };
  const studioKey = contextQueryKey(
    { ...studioPath, account: "alex", layer: "workspace" },
    "instructions",
  );
  const labKey = contextQueryKey(
    { ...labPath, account: "alex", layer: "workspace" },
    "instructions",
  );
  const draft = { current: "unfinished workbench input", remountKey: initial };
  queryClient.setQueryData(studioKey, { revision: 2 });
  queryClient.setQueryData(labKey, { revision: 4 });
  const proofA = sessionProof("alex", studioPath);
  const proofB = sessionProof("alex", labPath);
  const issuing = api.POST("/api/browser/pats", {
    body: {},
    headers: proofA(),
  });
  await issueSent.promise;
  authResponse = {
    ...auth,
    organizations: [
      {
        ...organization,
        workspaces: [space, { ...lab, lifecycle: "archived" }],
      },
    ],
  };
  await revalidateSession();
  assert.equal(identityEpoch(), draft.remountKey);
  assert.equal(draft.current, "unfinished workbench input");
  assert.equal(authorityGeneration(), generation + 1);
  assert.deepEqual(queryClient.getQueryData(studioKey), { revision: 2 });
  assert.equal(queryClient.getQueryData(labKey), undefined);
  assert.throws(proofB, { name: "AbortError" });
  finishIssue(globalThis.Response.json({ token: "one-time" }, { status: 201 }));
  assert.equal((await issuing).data.token, "one-time");
  assert.equal(proofA()["x-owlspace-csrf"], "token");

  const read = api.GET(
    "/api/browser/organizations/{org}/workspaces/{workspace}/instructions",
    { params: { path: studioPath } },
  );
  const rejected = assert.rejects(read, { name: "AbortError" });
  await readSent.promise;
  authResponse = {
    ...authResponse,
    organizations: [{ ...organization, workspaces: [lab] }],
  };
  await revalidateSession();
  finishOldRead(globalThis.Response.json({ items: ["no longer authorized"] }));
  await rejected;
  assert.equal(queryClient.getQueryData(studioKey), undefined);
  assert.throws(proofA, { name: "AbortError" });
  assert.equal(sent, 0);

  queryClient.setQueryData(
    accountKey("setup", "status"),
    "clear on account switch",
  );
  authResponse = { ...auth, account_id: "robin", csrf_token: "another-token" };
  await revalidateSession();
  assert.equal(identityEpoch(), initial + 1);
  assert.equal(
    queryClient.getQueryData(accountKey("setup", "status")),
    undefined,
  );
  queryClient.setQueryData(accountKey("setup", "status"), "clear on logout");
  clearIdentity();
  assert.equal(identityEpoch(), initial + 2);
  assert.equal(queryClient.getQueryCache().getAll().length, 0);
  await revalidateSession();
  queryClient.setQueryData(
    accountKey("setup", "status"),
    "clear on session expiry",
  );
  authResponse = null;
  await revalidateSession();
  assert.equal(identityEpoch(), initial + 3);
  assert.equal(
    queryClient.getQueryData(accountKey("setup", "status")),
    undefined,
  );
});

test("403 and 404 discard data of a previously authorized managed query", async (t) => {
  const vite = await applicationModules(t);
  const { queryClient, ApiError } = await vite.ssrLoadModule(
    "/src/api/session.ts",
  );
  for (const status of [403, 404]) {
    const queryKey = orgKey("design", "org-members", "list");
    queryClient.setQueryData(queryKey, [{ account_id: "old-secret" }]);
    // TanStack keeps the last successful data on refetch failure unless explicit policy redacts it.
    await assert.rejects(
      queryClient.fetchQuery({
        queryKey,
        staleTime: 0,
        meta: { clearOnAccessLoss: true },
        queryFn: () => {
          throw new ApiError(status);
        },
      }),
      { status },
    );
    assert.equal(queryClient.getQueryData(queryKey), undefined);
    assert.equal(queryClient.getQueryState(queryKey).error.status, status);
  }
  queryClient.clear();
});

test("a delayed 401 from an invalidated Browser session cannot clear the replacement session for the same account", async (t) => {
  let auth = { ...administrator, csrf_token: "old-token" };
  const requested = Promise.withResolvers();
  const response = Promise.withResolvers();
  const vite = await applicationModules(t, {
    fetch: async (request) => {
      if (new URL(request.url).pathname.endsWith("/auth/session"))
        return globalThis.Response.json(auth);
      requested.resolve();
      return response.promise;
    },
  });
  const { api, identityEpoch, revalidateSession, queryClient } =
    await vite.ssrLoadModule("/src/api/session.ts");
  await revalidateSession();
  const epoch = identityEpoch();
  const old = api.GET("/api/browser/capabilities");
  const stale = assert.rejects(old, { name: "AbortError" });
  await requested.promise;
  auth = { ...auth, csrf_token: "replacement-token" };
  await revalidateSession();
  assert.equal(identityEpoch(), epoch + 1);
  queryClient.setQueryData(accountKey("setup", "status"), "keep");
  response.resolve(new globalThis.Response(null, { status: 401 }));
  await stale;
  assert.equal(identityEpoch(), epoch + 1);
  assert.equal(queryClient.getQueryData(accountKey("setup", "status")), "keep");
  queryClient.clear();
});

for (const [source, outcome] of [
  ["BroadcastChannel", "logout"],
  ["BroadcastChannel", "account switch"],
  ["BroadcastChannel", "network failure"],
  ["BFCache", "network failure"],
]) {
  test(`${source} retires an in-flight session read before rechecking after ${outcome}`, async (t) => {
    const auth = { ...administrator, csrf_token: "old-token" };
    const replacement = {
      ...auth,
      account_id: "robin",
      csrf_token: "new-token",
    };
    const beforeHint = Promise.withResolvers();
    const beforeHintSent = Promise.withResolvers();
    const afterHint = Promise.withResolvers();
    const afterHintSent = Promise.withResolvers();
    const requests = [];
    const oldConnector = Promise.withResolvers();
    const connectorSent = Promise.withResolvers();
    const tabEvents = new globalThis.EventTarget();
    const channelEvents = new globalThis.EventTarget();
    const broadcast = t.mock.fn();
    const vite = await applicationModules(t, {
      window: tabEvents,
      BroadcastChannel: class {
        constructor(name) {
          assert.equal(name, "owlspace.session");
        }
        addEventListener(...args) {
          channelEvents.addEventListener(...args);
        }
        postMessage = broadcast;
      },
      fetch: (request) => {
        if (new URL(request.url).pathname.endsWith("/connectors")) {
          connectorSent.resolve(request);
          return oldConnector.promise;
        }
        assert.equal(
          new URL(request.url).pathname,
          "/api/browser/auth/session",
        );
        requests.push(request);
        // Model a server response generated before the hint that still reaches
        // the client even if aborting the local request was too late.
        if (requests.length === 1) return globalThis.Response.json(auth);
        if (requests.length === 2) {
          beforeHintSent.resolve();
          return beforeHint.promise;
        }
        if (requests.length === 3) {
          afterHintSent.resolve();
          return afterHint.promise;
        }
        throw Error("unexpected session read");
      },
    });
    const {
      identityEpoch,
      onIdentityCleared,
      queryClient,
      revalidateSession,
      sessionProof,
    } = await vite.ssrLoadModule("/src/api/session.ts");
    const { connectorListOptions, composioConfigOptions } =
      await vite.ssrLoadModule("/src/api/connectors.ts");
    await revalidateSession();
    const connectors = connectorListOptions({
      org: "design",
      scope: "workspace",
      workspace: "studio",
    });
    const config = composioConfigOptions("design");
    queryClient.setQueryData(connectors.queryKey, {
      connectors: [{ id: "private-connector" }],
    });
    queryClient.setQueryData(config.queryKey, {
      configured: true,
      configuration_revision: 8,
    });
    const observer = new QueryObserver(queryClient, connectors);
    t.after(observer.subscribe(() => {}));
    const connectorRead = observer.refetch();
    const connectorRequest = await connectorSent.promise;
    assert.equal(
      observer.getCurrentResult().data.connectors[0].id,
      "private-connector",
    );
    const epoch = identityEpoch();
    const oldProof = sessionProof("alex");
    const reset = t.mock.fn();
    const stop = onIdentityCleared(reset);
    t.after(stop);
    queryClient.setQueryData(orgKey("design", "org-members", "list"), [
      "old-private-data",
    ]);
    const stale = assert.rejects(revalidateSession(), { name: "AbortError" });
    await beforeHintSent.promise;
    assert.equal(requests.length, 2);
    tabEvents.dispatchEvent(new globalThis.Event("pageshow"));
    assert.equal(identityEpoch(), epoch);
    if (source === "BroadcastChannel") {
      channelEvents.dispatchEvent(
        new globalThis.MessageEvent("message", { data: "session-changed" }),
      );
    } else {
      tabEvents.dispatchEvent(
        Object.assign(new globalThis.Event("pageshow"), { persisted: true }),
      );
    }
    assert.equal(identityEpoch(), epoch + 1);
    assert.equal(reset.mock.callCount(), 1);
    assert.equal(broadcast.mock.callCount(), 0);
    assert.throws(oldProof, { name: "AbortError" });
    assert.equal(queryClient.getQueryCache().getAll().length, 0);
    assert.equal(requests[1].signal.aborted, true);
    await afterHintSent.promise;
    assert.equal(requests.length, 3);
    assert.equal(requests[2].signal.aborted, false);
    assert.equal(requests[2].cache, "no-store");
    assert.equal(connectorRequest.signal.aborted, true);
    oldConnector.resolve(
      globalThis.Response.json({
        connectors: [{ id: "late-private-connector" }],
      }),
    );
    await connectorRead;
    assert.equal(queryClient.getQueryData(connectors.queryKey), undefined);
    assert.equal(queryClient.getQueryData(config.queryKey), undefined);

    // A read from the new Experience may join only the post-hint request.
    const current = revalidateSession();
    assert.equal(requests.length, 3);
    beforeHint.resolve(globalThis.Response.json(auth));
    await stale;
    assert.equal(
      queryClient.getQueryData(
        accountKey("session", "current", { epoch: epoch + 1 }),
      ),
      undefined,
    );
    if (outcome === "network failure") {
      const failed = assert.rejects(current, /offline/);
      afterHint.reject(Error("offline"));
      await failed;
      assert.equal(queryClient.getQueryCache().getAll().length, 0);
      assert.throws(sessionProof("alex"), { name: "AbortError" });
    } else {
      afterHint.resolve(
        outcome === "logout"
          ? new globalThis.Response(null, { status: 401 })
          : globalThis.Response.json(replacement),
      );
      const expected = outcome === "logout" ? null : replacement;
      assert.deepEqual(await current, expected);
      assert.deepEqual(
        queryClient.getQueryData(
          accountKey("session", "current", { epoch: epoch + 1 }),
        ),
        expected,
      );
      assert.equal(
        queryClient.getQueryData(orgKey("design", "org-members", "list")),
        undefined,
      );
    }
    assert.equal(identityEpoch(), epoch + 1);
    assert.equal(requests.length, 3);
    queryClient.clear();
  });
}

test("Connector observers follow workspace authority without invalidating unrelated drafts or reads", async (t) => {
  const lab = { ...space, workspace_id: "lab" };
  const org = organization.organization_id;
  const auth = {
    ...administrator,
    csrf_token: "proof",
    organizations: [{ ...organization, workspaces: [space, lab] }],
  };
  let current = auth;
  const delayed = Promise.withResolvers();
  const sent = Promise.withResolvers();
  const server = await applicationModules(t, {
    fetch: async (request) => {
      if (request.url.endsWith("/auth/session"))
        return globalThis.Response.json(current);
      assert.equal(
        new URL(request.url).pathname,
        `/api/browser/organizations/${org}/workspaces/lab/connectors`,
      );
      sent.resolve(request);
      // Complete independently of the AbortSignal to model a late server response.
      return delayed.promise;
    },
  });
  const { queryClient, revalidateSession, identityEpoch, sessionProof } =
    await server.ssrLoadModule("/src/api/session.ts");
  const {
    connectorAuthorityScope,
    connectorListOptions,
    connectorDetailOptions,
    composioConfigOptions,
    composioToolkitOptions,
  } = await server.ssrLoadModule("/src/api/connectors.ts");
  const a = { scope: "workspace", org, workspace: "studio" };
  const b = { ...a, workspace: "lab" };
  const personal = { ...a, scope: "personal" };
  const orgScope = { ...b, scope: "organization" };
  const item = { id: "mcp", configuration_revision: 1, catalog_revision: 1 };
  const listA = connectorListOptions(a);
  const listB = connectorListOptions(b);
  const listPersonal = connectorListOptions(personal);
  const listOrg = connectorListOptions(orgScope);
  const detailA = connectorDetailOptions(a, item);
  const detailB = connectorDetailOptions(b, item);
  const config = composioConfigOptions(org);
  const catalog = composioToolkitOptions(org, 7, "");
  assert.deepEqual(queryAuthorityScope(listA.queryKey), {
    org,
    workspace: "studio",
  });
  assert.deepEqual(queryAuthorityScope(detailB.queryKey), {
    org,
    workspace: "lab",
  });
  assert.deepEqual(queryAuthorityScope(listPersonal.queryKey), { org });
  assert.deepEqual(queryAuthorityScope(listOrg.queryKey), { org });
  assert.notDeepEqual(listPersonal.queryKey, listOrg.queryKey);
  assert.notDeepEqual(
    detailB.queryKey,
    connectorDetailOptions(b, { ...item, catalog_revision: 2 }).queryKey,
  );
  await revalidateSession();
  const epoch = identityEpoch();
  const proofA = sessionProof("alex", connectorAuthorityScope(a));
  const proofB = sessionProof("alex", connectorAuthorityScope(b));
  const proofPersonal = sessionProof("alex", connectorAuthorityScope(personal));
  const live = { connectors: [item] };
  for (const { queryKey } of [
    listA,
    listB,
    listPersonal,
    listOrg,
    detailA,
    detailB,
    config,
    catalog,
  ]) {
    queryClient.setQueryData(queryKey, live);
  }
  const unrelated = connectorListOptions({ ...a, org: "somewhere-else" });
  queryClient.setQueryData(unrelated.queryKey, live);
  queryClient.setQueryData(accountKey("connector-presets", "list"), [
    { key: "github" },
  ]);
  const activeA = new QueryObserver(queryClient, listA);
  const activeB = new QueryObserver(queryClient, listB);
  t.after(activeA.subscribe(() => {}));
  t.after(activeB.subscribe(() => {}));
  t.after(() => queryClient.clear());
  const bFetch = activeB.refetch();
  const oldBRequest = await sent.promise;
  current = {
    ...auth,
    organizations: [
      {
        ...organization,
        workspaces: [space, { ...lab, lifecycle: "archived" }],
      },
    ],
  };
  await revalidateSession();
  assert.equal(identityEpoch(), epoch);
  assert.deepEqual(proofA(), { "x-owlspace-csrf": "proof" });
  assert.deepEqual(proofPersonal(), { "x-owlspace-csrf": "proof" });
  assert.throws(proofB, { name: "AbortError" });
  assert.equal(oldBRequest.signal.aborted, true);
  for (const options of [listB, detailB])
    assert.equal(queryClient.getQueryData(options.queryKey), undefined);
  for (const options of [
    listA,
    detailA,
    listOrg,
    listPersonal,
    config,
    catalog,
  ])
    assert.equal(queryClient.getQueryData(options.queryKey), live);
  assert.equal(activeA.getCurrentResult().data, live);
  delayed.resolve(globalThis.Response.json({ connectors: [{ id: "old-b" }] }));
  await bFetch;
  assert.equal(queryClient.getQueryData(listB.queryKey), undefined);

  // A workspace read downgrade clears that scope, then an organizational demotion clears every affected namespace.
  current = {
    ...auth,
    organizations: [
      {
        ...organization,
        workspaces: [{ ...space, effective_role: "viewer" }, lab],
      },
    ],
  };
  await revalidateSession();
  assert.throws(proofA, { name: "AbortError" });
  assert.equal(queryClient.getQueryData(listA.queryKey), undefined);
  assert.equal(queryClient.getQueryData(detailA.queryKey), undefined);
  assert.equal(queryClient.getQueryData(config.queryKey), live);
  current = {
    ...current,
    organizations: [{ ...current.organizations[0], role: "member" }],
  };
  await revalidateSession();
  assert.equal(identityEpoch(), epoch);
  assert.throws(proofPersonal, { name: "AbortError" });
  for (const options of [listOrg, listPersonal, config, catalog])
    assert.equal(queryClient.getQueryData(options.queryKey), undefined);
  assert.equal(queryClient.getQueryData(unrelated.queryKey), live);
  assert.deepEqual(
    queryClient.getQueryData(accountKey("connector-presets", "list")),
    [{ key: "github" }],
  );
});

test("protected Connector observers do not revive denied list, detail, config, or toolkit data on 5xx", async (t) => {
  const vite = await applicationModules(t);
  const { queryClient, ApiError } = await vite.ssrLoadModule(
    "/src/api/session.ts",
  );
  const { readable } = await vite.ssrLoadModule("/src/api/workspace.ts");
  const {
    connectorListOptions,
    connectorDetailOptions,
    composioConfigOptions,
    composioToolkitOptions,
  } = await vite.ssrLoadModule("/src/api/connectors.ts");
  const location = { org: "design", workspace: "studio", scope: "workspace" };
  const item = { id: "mcp", configuration_revision: 1, catalog_revision: 2 };
  const options = [
    connectorDetailOptions(location, item),
    composioConfigOptions(location.org),
    composioToolkitOptions(location.org, 4, ""),
    connectorListOptions(location),
  ];
  const list = options.at(-1).queryKey;
  queryClient.setQueryData(list, { connectors: [item] });
  for (const [index, option] of options.entries()) {
    let status = index === 0 ? 404 : 403;
    const data = { private: index };
    queryClient.setQueryData(option.queryKey, data);
    const observer = new QueryObserver(queryClient, {
      ...option,
      queryFn: () => {
        throw new ApiError(status);
      },
    });
    const stop = observer.subscribe(() => {});
    try {
      assert.deepEqual(readable(observer.getCurrentResult()), data);
      const denied = await observer.refetch();
      assert.equal(denied.error.status, status);
      assert.equal(readable(denied), undefined);
      assert.equal(queryClient.getQueryData(option.queryKey), undefined);
      status = 503;
      const failed = await observer.refetch();
      assert.equal(failed.error.status, 503);
      assert.equal(readable(failed), undefined);
      if (index === 0)
        assert.deepEqual(queryClient.getQueryData(list), {
          connectors: [item],
        });
    } finally {
      stop();
    }
  }
  assert.notDeepEqual(
    composioToolkitOptions(location.org, 5, "").queryKey,
    options[2].queryKey,
  );
  queryClient.clear();
});

for (const transition of [
  "account switch",
  "org demotion",
  "403 on config read",
]) {
  test(`a late Composio PUT body is discarded after ${transition}`, async (t) => {
    const org = organization.organization_id;
    const initial = { ...administrator, csrf_token: "old-proof" };
    const replacement = {
      ...initial,
      account_id: "robin",
      csrf_token: "new-proof",
    };
    const demoted = {
      ...initial,
      organizations: [{ ...organization, role: "member" }],
    };
    let session = initial;
    const oldSettings = { configured: true, configuration_revision: 1 };
    const lateSettings = { configured: true, configuration_revision: 2 };
    const freshSettings = { configured: true, configuration_revision: 9 };
    const parsing = Promise.withResolvers();
    let stream;
    const body = new globalThis.ReadableStream(
      {
        start(controller) {
          stream = controller;
        },
        pull() {
          parsing.resolve();
        },
      },
      { highWaterMark: 0 },
    );
    const currentRead = Promise.withResolvers();
    const currentReadSent = Promise.withResolvers();
    let denyConfig = transition === "403 on config read";
    let reads = 0;
    const vite = await applicationModules(t, {
      fetch: (request) => {
        const path = new URL(request.url).pathname;
        if (path.endsWith("/auth/session"))
          return globalThis.Response.json(session);
        assert.equal(
          path,
          `/api/browser/organizations/${org}/connectors/composio/config`,
        );
        if (request.method === "PUT") {
          assert.equal(request.headers.get("x-owlspace-csrf"), "old-proof");
          return new globalThis.Response(body, {
            headers: { "Content-Type": "application/json" },
          });
        }
        assert.equal(request.method, "GET");
        reads++;
        if (denyConfig)
          return globalThis.Response.json({ code: "denied" }, { status: 403 });
        currentReadSent.resolve(request);
        return currentRead.promise;
      },
    });
    const { queryClient, revalidateSession } = await vite.ssrLoadModule(
      "/src/api/session.ts",
    );
    const { composioConfigOptions, composioToolkitOptions } =
      await vite.ssrLoadModule("/src/api/connectors.ts");
    const { writeComposioKey } = await vite.ssrLoadModule(
      "/src/pages/connectors/composio-write.ts",
    );
    const config = composioConfigOptions(org);
    const toolkit = composioToolkitOptions(org, 9, "");
    await revalidateSession();
    queryClient.setQueryData(config.queryKey, oldSettings);
    const saved = t.mock.fn();
    const write = writeComposioKey(
      "alex",
      org,
      { kind: "edit", input: { api_key: "fixture-key", expected_revision: 1 } },
      saved,
    );
    const discarded = assert.rejects(write, { name: "AbortError" });
    // The real client's body reader pulls only after its onResponse session check ran.
    await parsing.promise;
    if (denyConfig) {
      const observer = new QueryObserver(queryClient, config);
      const stop = observer.subscribe(() => {});
      assert.equal((await observer.refetch()).error.status, 403);
      stop();
      denyConfig = false;
      assert.equal(queryClient.getQueryData(config.queryKey), undefined);
    } else {
      session = transition === "account switch" ? replacement : demoted;
      await revalidateSession();
      assert.equal(queryClient.getQueryData(config.queryKey), undefined);
      queryClient.setQueryData(config.queryKey, freshSettings);
    }
    const currentToolkit = [{ slug: "new-toolkit" }];
    queryClient.setQueryData(toolkit.queryKey, currentToolkit);
    const observer = new QueryObserver(queryClient, {
      ...config,
      refetchOnMount: false,
      retryOnMount: false,
    });
    t.after(observer.subscribe(() => {}));
    const freshRead = observer.refetch();
    const freshRequest = await currentReadSent.promise;
    stream.enqueue(
      new globalThis.TextEncoder().encode(JSON.stringify(lateSettings)),
    );
    stream.close();
    await discarded;
    assert.equal(saved.mock.callCount(), 0);
    assert.equal(freshRequest.signal.aborted, false);
    assert.equal(
      queryClient.getQueryData(config.queryKey),
      transition === "403 on config read" ? undefined : freshSettings,
    );
    assert.equal(queryClient.getQueryData(toolkit.queryKey), currentToolkit);
    currentRead.resolve(globalThis.Response.json(freshSettings));
    assert.deepEqual((await freshRead).data, freshSettings);
    assert.equal(reads, transition === "403 on config read" ? 2 : 1);
    queryClient.clear();
  });
}

test("Composio key deletion invalidates the current org without synthesizing a config response", async (t) => {
  const org = organization.organization_id;
  const vite = await applicationModules(t, {
    fetch: (request) => {
      const url = new URL(request.url);
      if (url.pathname.endsWith("/auth/session")) {
        return globalThis.Response.json({
          ...administrator,
          csrf_token: "proof",
        });
      }
      assert.equal(request.method, "DELETE");
      assert.equal(
        url.pathname,
        `/api/browser/organizations/${org}/connectors/composio/config`,
      );
      assert.equal(url.searchParams.get("expected_revision"), "6");
      return new globalThis.Response(null, { status: 204 });
    },
  });
  const { queryClient, revalidateSession } = await vite.ssrLoadModule(
    "/src/api/session.ts",
  );
  const { composioConfigOptions, connectorListOptions } =
    await vite.ssrLoadModule("/src/api/connectors.ts");
  const { writeComposioKey } = await vite.ssrLoadModule(
    "/src/pages/connectors/composio-write.ts",
  );
  const config = composioConfigOptions(org);
  const workspace = "studio";
  await revalidateSession();
  const previousConfig = { configured: true, configuration_revision: 6 };
  queryClient.setQueryData(config.queryKey, previousConfig);
  const ownKeys = ["workspace", "personal", "organization"].map(
    (scope) => connectorListOptions({ org, workspace, scope }).queryKey,
  );
  const otherKey = connectorListOptions({
    org: "unrelated",
    workspace,
    scope: "workspace",
  }).queryKey;
  for (const key of [...ownKeys, otherKey])
    queryClient.setQueryData(key, { connectors: [] });
  const saved = t.mock.fn(() =>
    assert.equal(
      queryClient.getQueryState(config.queryKey).isInvalidated,
      false,
    ),
  );
  await writeComposioKey("alex", org, { kind: "remove", revision: 6 }, saved);
  assert.equal(saved.mock.callCount(), 1);
  assert.equal(queryClient.getQueryState(config.queryKey).isInvalidated, true);
  assert.equal(queryClient.getQueryData(config.queryKey), previousConfig);
  for (const key of ownKeys)
    assert.equal(queryClient.getQueryState(key).isInvalidated, true);
  assert.equal(queryClient.getQueryState(otherKey).isInvalidated, false);
  queryClient.clear();
});

test("hydrated message and comment bodies are purged on scoped downgrade, denial and identity change", async (t) => {
  const vite = await applicationModules(t);
  const { discussionDetailKey } = await vite.ssrLoadModule(
    "/src/api/discussion-projection.ts",
  );
  const { ApiError, clearIdentity, queryClient } = await vite.ssrLoadModule(
    "/src/api/session.ts",
  );
  const details = ["channels", "cards"].map((domain) =>
    discussionDetailKey(
      { org: "design", workspace: "studio" },
      domain,
      "owner",
      { id: "entry", revision: 3 },
      0,
    ),
  );
  const unrelated = discussionDetailKey(
    { org: "design", workspace: "other" },
    "cards",
    "owner",
    { id: "entry", revision: 3 },
    0,
  );
  const payload = { body: "hydrated" };
  for (const key of [...details, unrelated])
    queryClient.setQueryData(key, payload);
  clearRuntimeAuthorityCache(queryClient, [
    { org: "design", workspace: "studio" },
  ]);
  for (const key of details)
    assert.equal(queryClient.getQueryData(key), undefined);
  assert.deepEqual(queryClient.getQueryData(unrelated), payload);
  for (const [index, queryKey] of details.entries()) {
    queryClient.setQueryData(queryKey, payload);
    const status = index === 0 ? 404 : 403;
    await assert.rejects(
      queryClient.fetchQuery({
        queryKey,
        staleTime: 0,
        meta: { clearOnAccessLoss: true },
        queryFn: () => {
          throw new ApiError(status);
        },
      }),
      { status },
    );
    assert.equal(queryClient.getQueryData(queryKey), undefined);
  }
  clearIdentity(false);
  assert.equal(queryClient.getQueryData(unrelated), undefined);
});

for (const change of ["workspace downgrade", "organization suspension"]) {
  test(`active comment attachment reads stop exposing the old delete grant upon ${change}`, async (t) => {
    const local = {
      org: "design",
      workspace: "studio",
      card: "card",
      comment: "comment",
    };
    const other = { ...local, org: "independent" };
    let session = { ...administrator, csrf_token: "original-proof" };
    const pending = Promise.withResolvers();
    let changed = false;
    const old = {
      id: "attachment",
      filename: "file",
      available: true,
      can_delete: true,
      owner_kind: "card_comment",
      comment_revision: 5,
    };
    const fresh = { ...old, can_delete: false };
    const vite = await applicationModules(t, {
      fetch: async (request) => {
        const path = new URL(request.url).pathname;
        if (path.endsWith("/auth/session"))
          return globalThis.Response.json(session);
        if (path.includes("/organizations/design/") && changed) {
          await pending.promise;
          return globalThis.Response.json([fresh]);
        }
        return globalThis.Response.json([old]);
      },
    });
    const { commentAttachmentsOptions } = await vite.ssrLoadModule(
      "/src/api/discussion-queries.ts",
    );
    const { attachmentRemoval, attachmentConfirmationCurrent } =
      await vite.ssrLoadModule("/src/api/attachment-model.ts");
    const { queryClient, revalidateSession, authorityGeneration } =
      await vite.ssrLoadModule("/src/api/session.ts");
    await revalidateSession();
    const previous = commentAttachmentsOptions(local, authorityGeneration());
    const unrelated = commentAttachmentsOptions(other, authorityGeneration());
    const cardSnapshot = workspaceKey(
      { org: "design", workspace: "studio" },
      "cards",
      "detail",
      { ownerId: "card" },
    );
    queryClient.setQueryData(cardSnapshot, {
      title: "keep the card and its editors",
    });
    const observer = new QueryObserver(queryClient, previous);
    t.after(observer.subscribe(() => {}));
    await observer.refetch();
    await queryClient.fetchQuery(unrelated);
    const confirmation = attachmentRemoval(observer.getCurrentResult().data[0]);
    assert.equal(confirmation.revision, 5);
    changed = true;
    session = {
      ...session,
      organizations: [
        change === "organization suspension"
          ? { ...organization, suspended: true }
          : {
              ...organization,
              workspaces: [{ ...space, effective_role: "viewer" }],
            },
      ],
    };
    await revalidateSession();
    assert.equal(queryClient.getQueryData(previous.queryKey), undefined);
    // The component updates the observer in place using useScopeGeneration(scope).
    observer.setOptions(
      commentAttachmentsOptions(local, authorityGeneration()),
    );
    assert.equal(observer.getCurrentResult().data, undefined);
    assert.deepEqual(queryClient.getQueryData(unrelated.queryKey), [old]);
    assert.equal(
      queryClient.getQueryData(cardSnapshot).title,
      "keep the card and its editors",
    );
    pending.resolve();
    assert.deepEqual((await observer.refetch({ cancelRefetch: false })).data, [
      fresh,
    ]);
    assert.equal(attachmentConfirmationCurrent(confirmation, fresh), false);
    assert.equal(attachmentRemoval(fresh), undefined);
    queryClient.clear();
  });
}

test("production discussion queries erase denied bodies, attachments and child caches, even after a 503", async (t) => {
  const vite = await applicationModules(t);
  const { channelOutbox } = await vite.ssrLoadModule(
    "/src/api/channel-outbox.ts",
  );
  const {
    channelAcknowledgments,
    channelHistoryOptions,
    cardCommentsOptions,
    messageAttachmentsOptions,
    commentAttachmentsOptions,
  } = await vite.ssrLoadModule("/src/api/discussion-queries.ts");
  const { discussionDetailKey } = await vite.ssrLoadModule(
    "/src/api/discussion-projection.ts",
  );
  const { cardOptions } = await vite.ssrLoadModule("/src/api/boards.ts");
  const { channelOptions } = await vite.ssrLoadModule(
    "/src/api/discussions.ts",
  );
  const { queryClient, api } = await vite.ssrLoadModule("/src/api/session.ts");
  const scope = { org: "design", workspace: "studio" };
  const channel = { ...scope, channel: "thread" };
  const card = { ...scope, card: "card" };
  const detail = { id: "entry", revision: 4, body: "previously hydrated" };
  const history = {
    messages: [{ ...detail, seq: 1 }],
    has_earlier: false,
    has_more: false,
  };
  const comments = { items: [detail] };
  const historyOptions = channelHistoryOptions(channel, 0);
  const localChannelKeys = [
    channelOutbox(channel, 0).queryKey,
    channelAcknowledgments(channel, 0).queryKey,
  ];
  const commentsOptions = cardCommentsOptions(card, 0);
  const childData = new Map([
    [historyOptions.queryKey, history],
    [commentsOptions.queryKey, { pages: [comments], pageParams: [""] }],
  ]);
  const attachment = [{ id: "attachment", can_delete: true }];
  const unrelated = commentAttachmentsOptions(
    { ...card, workspace: "another", comment: detail.id },
    0,
  ).queryKey;
  const sibling = commentAttachmentsOptions(
    { ...card, card: "different", comment: detail.id },
    0,
  ).queryKey;
  for (const key of [unrelated, sibling])
    queryClient.setQueryData(key, attachment);
  let status = 200;
  let data;
  t.mock.method(api, "GET", async () => ({
    data: status === 200 ? data : undefined,
    response: new globalThis.Response(null, { status }),
  }));
  const messageFiles = messageAttachmentsOptions(
    { ...channel, message: detail.id },
    0,
  );
  const commentFiles = commentAttachmentsOptions(
    { ...card, comment: detail.id },
    0,
  );
  const commentAnchor = discussionDetailKey(
    scope,
    "cards",
    card.card,
    { ...detail, revision: "latest" },
    0,
  );
  for (const [options, response, child, denial] of [
    [
      historyOptions,
      history,
      [
        discussionDetailKey(scope, "channels", channel.channel, detail, 0),
        messageFiles.queryKey,
        ...localChannelKeys,
      ],
      403,
    ],
    [
      commentsOptions,
      comments,
      [
        discussionDetailKey(scope, "cards", card.card, detail, 0),
        commentAnchor,
        commentFiles.queryKey,
      ],
      404,
    ],
    [
      channelOptions(channel),
      { id: channel.channel },
      [historyOptions.queryKey, messageFiles.queryKey, ...localChannelKeys],
      403,
    ],
    [
      cardOptions(scope, "42"),
      { id: card.card },
      [commentsOptions.queryKey, commentAnchor, commentFiles.queryKey],
      404,
    ],
    [messageFiles, attachment, [], 404],
    [commentFiles, attachment, [], 403],
  ]) {
    status = 200;
    data = response;
    const observer =
      "initialPageParam" in options
        ? new InfiniteQueryObserver(queryClient, options)
        : new QueryObserver(queryClient, options);
    const stop = observer.subscribe(() => {});
    assert.ok((await observer.refetch()).data);
    for (const key of child)
      queryClient.setQueryData(key, childData.get(key) ?? detail);
    for (const hiddenStatus of [denial, 503]) {
      status = hiddenStatus;
      const current = await observer.refetch();
      assert.equal(current.error.status, hiddenStatus);
      assert.equal(current.data, undefined);
      assert.equal(queryClient.getQueryData(options.queryKey), undefined);
      for (const key of child)
        assert.equal(queryClient.getQueryData(key), undefined);
      for (const key of [unrelated, sibling])
        assert.deepEqual(queryClient.getQueryData(key), attachment);
    }
    stop();
  }
  queryClient.clear();
});

test("a validated deployment link stays same-origin after path normalization", async (t) => {
  const vite = await applicationModules(t);
  const { sameOriginPath } = await vite.ssrLoadModule(
    "/src/shell/extension-surfaces.ts",
  );
  assert.equal(
    sameOriginPath("/section/..//outside.test/settings?mode=review#anchor"),
    "https://owlspace.test//outside.test/settings?mode=review#anchor",
  );
  assert.equal(
    sameOriginPath("/billing/orgs/1?mode=review#anchor"),
    "https://owlspace.test/billing/orgs/1?mode=review#anchor",
  );
  assert.equal(sameOriginPath("//outside.test/settings"), null);
  assert.equal(sameOriginPath("https://outside.test/settings"), null);
});

test("switching to a second Machine loads that editor's data and writes only to its instruction route", async (t) => {
  const vite = await applicationModules(t);
  const { api, queryClient } = await vite.ssrLoadModule("/src/api/session.ts");
  const { SchedulingInstructions } = await vite.ssrLoadModule(
    "/src/pages/fleet/SchedulingInstructions.tsx",
  );
  const { schedulingInstructionsOptions, updateSchedulingInstructions } =
    await vite.ssrLoadModule("/src/api/fleet.ts");
  const a = { org: "design", workspace: "studio", machine: "a" };
  const b = { ...a, machine: "b" };
  const get = t.mock.method(api, "GET", (_route, { params: { path } }) => ({
    data: { instructions: `Loaded ${path.machine}` },
    response: new globalThis.Response(),
  }));
  const put = t.mock.method(api, "PUT", () => ({
    response: new globalThis.Response(null, { status: 204 }),
  }));
  await queryClient.fetchQuery(schedulingInstructionsOptions(a));
  await queryClient.fetchQuery(schedulingInstructionsOptions(b));
  const editor = (path) =>
    renderToStaticMarkup(
      createElement(
        QueryClientProvider,
        { client: queryClient },
        createElement(SchedulingInstructions, { path, edit: true }),
      ),
    );
  assert.match(editor(a), /Loaded a/);
  assert.match(editor(b), /Loaded b/);
  assert.doesNotMatch(editor(b), /Loaded a/);
  await updateSchedulingInstructions(b, "Edited b");
  assert.equal(get.mock.callCount(), 2);
  assert.deepEqual(
    put.mock.calls.map(({ arguments: args }) => args),
    [
      [
        "/api/browser/organizations/{org}/workspaces/{workspace}/machines/{machine}/instructions",
        { params: { path: b }, body: { instructions: "Edited b" } },
      ],
    ],
  );
  queryClient.clear();
});

test("a denied runtime read clears instructions, connections, bindings, catalog, and webhook before a network retry", async (t) => {
  const vite = await applicationModules(t);
  const { api, queryClient } = await vite.ssrLoadModule("/src/api/session.ts");
  const { readable } = await vite.ssrLoadModule("/src/api/workspace.ts");
  const { schedulingInstructionsOptions } =
    await vite.ssrLoadModule("/src/api/fleet.ts");
  const { cloudBindingOptions } = await vite.ssrLoadModule("/src/api/fleet.ts");
  const { cloudConnectionsOptions } =
    await vite.ssrLoadModule("/src/api/fleet.ts");
  const { cloudWebhookOptions } = await vite.ssrLoadModule(
    "/src/pages/cloud/CloudWebhook.tsx",
  );
  const { catalogOptions } = await vite.ssrLoadModule(
    "/src/pages/cloud/Catalog.tsx",
  );
  const scope = { org: "design", workspace: "studio" };
  const machine = { org: scope.org, machine_id: "machine" };
  const privateValue = { text: "authorized payload" };
  let response = "success";
  t.mock.method(api, "GET", () => {
    if (response === "network error") throw new TypeError("network error");
    if (response === "denied")
      return { response: new globalThis.Response(null, { status: 403 }) };
    return { data: privateValue, response: new globalThis.Response() };
  });
  for (const option of [
    schedulingInstructionsOptions({ ...scope, machine: machine.machine_id }),
    cloudConnectionsOptions(scope.org),
    cloudBindingOptions(scope, machine.machine_id, "agent"),
    catalogOptions(machine),
    cloudWebhookOptions(machine),
  ]) {
    response = "success";
    assert.deepEqual(await queryClient.fetchQuery(option), privateValue);
    const observer = new QueryObserver(queryClient, option);
    const stop = observer.subscribe(() => {});
    try {
      assert.deepEqual(readable(observer.getCurrentResult()), privateValue);
      response = "denied";
      const denied = await observer.refetch();
      assert.equal(denied.error.status, 403);
      assert.equal(queryClient.getQueryData(option.queryKey), undefined);
      response = "network error";
      const failed = await observer.refetch();
      assert.equal(failed.error.message, "network error");
      assert.equal(readable(failed), undefined);
    } finally {
      stop();
    }
  }
  queryClient.clear();
});

test("workspace machine Agent projections have a shared access-loss key and scoped requests", async (t) => {
  const vite = await applicationModules(t);
  const { machineAgentsOptions, workspaceAgentsOptions } =
    await vite.ssrLoadModule("/src/api/fleet.ts");
  const { api } = await vite.ssrLoadModule("/src/api/session.ts");
  const data = [{ agent_id: "release" }];
  const get = t.mock.method(api, "GET", async () => ({
    data,
    response: new globalThis.Response(),
  }));
  const scope = { org: "design", workspace: "studio" };
  const workspaceOptions = workspaceAgentsOptions(scope);
  assert.deepEqual(
    workspaceOptions.queryKey,
    workspaceAgentsOptions({ ...scope }).queryKey,
  );
  assert.notDeepEqual(
    workspaceOptions.queryKey,
    workspaceAgentsOptions({ ...scope, workspace: "other" }).queryKey,
  );
  assert.equal(workspaceOptions.meta.clearOnAccessLoss, true);
  const signal = new globalThis.AbortController().signal;
  assert.equal(await workspaceOptions.queryFn({ signal }), data);
  assert.deepEqual(get.mock.calls[0].arguments, [
    "/api/browser/organizations/{org}/workspaces/{workspace}/agents",
    { params: { path: scope }, signal },
  ]);

  const options = machineAgentsOptions(scope, "machine");
  assert.deepEqual(
    options.queryKey,
    machineAgentsOptions({ ...scope }, "machine").queryKey,
  );
  assert.notDeepEqual(
    options.queryKey,
    machineAgentsOptions(scope, "other").queryKey,
  );
  assert.notDeepEqual(
    options.queryKey,
    machineAgentsOptions({ ...scope, workspace: "other" }, "machine").queryKey,
  );
  assert.equal(options.meta.clearOnAccessLoss, true);
  assert.equal(await options.queryFn({ signal }), data);
  assert.deepEqual(get.mock.calls[1].arguments, [
    "/api/browser/organizations/{org}/workspaces/{workspace}/machines/{machine}/agents",
    { params: { path: { ...scope, machine: "machine" } }, signal },
  ]);
});

test("opening an Agent DM retries the same bodyless PUT and returns the server channel", async (t) => {
  const vite = await applicationModules(t);
  const { openDm } = await vite.ssrLoadModule("/src/api/discussions.ts");
  const { api, ApiError } = await vite.ssrLoadModule("/src/api/session.ts");
  const channel = {
    id: "dm",
    kind: "dm",
    dm_agent_id: "release",
    dm_user_account_id: "alex",
  };
  const put = t.mock.method(api, "PUT", async () => ({
    data: channel,
    response: new globalThis.Response(),
  }));
  put.mock.mockImplementationOnce(async () => ({
    error: { code: "unavailable" },
    response: new globalThis.Response(null, { status: 503 }),
  }));
  const scope = { org: "design", workspace: "studio" };
  await assert.rejects(
    openDm(scope, "agent", "release"),
    (error) => error instanceof ApiError && error.status === 503,
  );
  assert.equal(await openDm(scope, "agent", "release"), channel);
  assert.equal(await openDm(scope, "agent", "release"), channel);
  assert.deepEqual(
    put.mock.calls.map((call) => call.arguments),
    Array.from({ length: 3 }, () => [
      "/api/browser/organizations/{org}/workspaces/{workspace}/agent-dms/{agent}",
      { params: { path: { ...scope, agent: "release" } } },
    ]),
  );
});

test("runtime selection verification needs a fresh isolated observation, not a quota number", async (t) => {
  const vite = await applicationModules(t);
  const { RuntimeAccountPolicy } = await vite.ssrLoadModule(
    "/src/pages/fleet/RuntimeAccountPolicy.tsx",
  );
  const slot = { slot_id: "managed-87654321", provider: "codex" };
  const observation = {
    ...slot,
    selectable: true,
    alias: "Daily subscription",
    usage: { status: "unavailable" },
  };
  const directory = {
    reporting: "enabled",
    registered_slots: [slot],
    accounts: [observation],
  };
  const choice = {
    mode: "managed",
    provider: "codex",
    ordered_slot_ids: [slot.slot_id],
    selected_slot_id: slot.slot_id,
  };
  const render = (overrides) =>
    renderToStaticMarkup(
      createElement(RuntimeAccountPolicy, {
        policy: { revision: 2, choice },
        provider: "codex",
        directory,
        applied: slot.slot_id,
        edit: true,
        ...overrides,
      }),
    );
  const verified = render({});
  assert.match(verified, /Daily subscription/);
  assert.doesNotMatch(verified, /awaiting verification|87654321/);
  for (const unverified of [
    undefined,
    { ...directory, reporting: "stale" },
    { ...directory, reporting: "disabled" },
    { ...directory, accounts: [] },
    { ...directory, accounts: [{ ...observation, selectable: false }] },
    { ...directory, reporting: "offline" },
  ]) {
    const html = render({ directory: unverified });
    assert.match(html, /awaiting verification/);
  }
  const exhaustedWindows = render({
    directory: {
      ...directory,
      accounts: [{ ...observation, usage: { status: "expired" } }],
    },
    account: { usage: { status: "expired" }, observed_at: 1890000000 },
  });
  assert.match(exhaustedWindows, /Usage is out of date/);
  assert.doesNotMatch(exhaustedWindows, /awaiting verification/);
  const native = render({
    policy: { revision: 3, choice: { mode: "native_default" } },
    applied: "native-12345678",
  });
  assert.match(native, /Follow this machine/);
  assert.doesNotMatch(native, /12345678|Signed in/);
});

test("machine registration and agent selection round-trip the same provider IDs", async (t) => {
  const vite = await applicationModules(t);
  const { managedProviders, providerHarness } = await vite.ssrLoadModule(
    "/src/pages/fleet/runtime-account-data.ts",
  );
  for (const [harness, provider] of [
    ["codex", "codex"],
    ["claude", "claude"],
    ["kimi-code", "kimi_code"],
    ["grok-build", "grok_build"],
    ["minimax-code", "mini_max_code"],
    ["opencode", "opencode"],
    ["qwen-code", "qwen_code"],
  ]) {
    assert.equal(managedProviders.get(harness), provider);
    assert.equal(providerHarness(provider), harness);
  }
  assert.equal(managedProviders.get("antigravity"), undefined);
});

test("a tentative choice grants one slot; a saved restriction only switches among explicitly allowed slots", async (t) => {
  const vite = await applicationModules(t);
  const { selectSlot, selectableSlots, slotNames } = await vite.ssrLoadModule(
    "/src/pages/fleet/runtime-account-data.ts",
  );
  const a = { provider: "codex", slot_id: "codex-11111111" };
  const b = { provider: "codex", slot_id: "codex-22222222" };
  const c = { provider: "codex", slot_id: "codex-33333333" };
  const kimi = { provider: "kimi_code", slot_id: "kimi-44444444" };
  assert.deepEqual(selectSlot(a, undefined).ordered_slot_ids, [a.slot_id]);
  const single = selectSlot(b, undefined);
  assert.deepEqual(single.ordered_slot_ids, [b.slot_id]);
  assert.deepEqual(selectableSlots([a, b, c, kimi], single), [b]);
  assert.equal(selectSlot(a, single), single);
  assert.equal(selectSlot(kimi, single), single);
  const edited = { ...single, ordered_slot_ids: [b.slot_id, a.slot_id] };
  assert.deepEqual(selectableSlots([a, b, c], edited), [b, a]);
  assert.deepEqual(selectSlot(a, edited), {
    ...edited,
    selected_slot_id: a.slot_id,
  });
  assert.deepEqual(selectableSlots([c], edited), []);
  assert.deepEqual(
    selectableSlots([a, b], { ...single, ordered_slot_ids: [] }),
    [],
  );
  assert.deepEqual(
    [...slotNames([a, b, kimi], new Map()).values()],
    ["Codex · 11111111", "Codex · 22222222", "Kimi Code"],
  );
});
