import assert from "node:assert/strict";
import { test } from "node:test";
import { QueryClient, QueryObserver } from "@tanstack/react-query";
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
  runtimeAuthorityFingerprint,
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
  // Load the app's TSX modules in Node without starting an HTTP listener or a browser.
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
  const { cloudBindingOptions } = await vite.ssrLoadModule(
    "/src/pages/cloud/CloudAgents.tsx",
  );
  const { cloudConnectionsOptions } = await vite.ssrLoadModule(
    "/src/pages/cloud/Connections.tsx",
  );
  const { catalogOptions } = await vite.ssrLoadModule(
    "/src/pages/cloud/Catalog.tsx",
  );
  const { machineBindingOptions } = await vite.ssrLoadModule(
    "/src/pages/fleet/Agents.tsx",
  );
  const { workspaceMachineOptions } = await vite.ssrLoadModule(
    "/src/components/ProjectPicker.tsx",
  );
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
    assert.notEqual(
      runtimeAuthorityFingerprint(administrator),
      runtimeAuthorityFingerprint(member),
    );
    clearRuntimeAuthorityCache(client);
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

test("runtime authority fingerprint ignores display metadata and ordering, but tracks lifecycle and workspace access", () => {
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
  assert.equal(
    runtimeAuthorityFingerprint(before),
    runtimeAuthorityFingerprint(reordered),
  );
  for (const changed of [
    { ...space, lifecycle: "archived" },
    { ...space, effective_role: "viewer" },
  ]) {
    const after = {
      ...administrator,
      organizations: [{ ...organization, workspaces: [changed] }],
    };
    assert.notEqual(
      runtimeAuthorityFingerprint(administrator),
      runtimeAuthorityFingerprint(after),
    );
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

test("Cloud Org query is never constructed or mounted after admin demotion", async () => {
  const client = new QueryClient();
  let prepared = 0;
  const mount = (role) =>
    organizationCloudQueries(
      workspaceCapabilities({ ...organization, role }, space).organizationAdmin,
      () => {
        prepared += 1;
        return {
          queryKey: ["cloud-connections", "design"],
          queryFn: async () => ["private-config"],
        };
      },
    );
  for (const role of ["member", "viewer"]) assert.deepEqual(mount(role), []);
  assert.equal(prepared, 0);
  const [admin] = mount("admin");
  assert.deepEqual(await client.fetchQuery(admin), ["private-config"]);
  clearRuntimeAuthorityCache(client);
  assert.deepEqual(mount("member"), []);
  assert.equal(prepared, 1);
  assert.equal(client.getQueryData(admin.queryKey), undefined);
});
