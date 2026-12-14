import assert from "node:assert/strict";
import { test } from "node:test";
import { QueryClient, QueryObserver } from "@tanstack/react-query";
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

test("Org admin demotion cancels stale Runtime queries and disables binding reads for a Member without the Machine", async () => {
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
  const client = new QueryClient();
  const privateQueries = [
    ["cloud-connections", "design"],
    ["cloud-catalog", "design", "machine"],
    ["cloud-webhook", "design", "machine"],
    ["cloud-binding", "design", "machine", "studio", "agent"],
    ["organization-machines", "design", true, "alex"],
    ["workspace-machines", "design", "studio"],
    [
      "machine-binding",
      { org: "design", workspace: "studio", machine: "machine" },
    ],
  ];
  const bindingKey = privateQueries[3];
  privateQueries.forEach((key) =>
    client.setQueryData(key, { remote_agent_id: "admin-only" }),
  );
  client.setQueryData(["workspace", "design", "studio", "cards"], ["card"]);
  let requestCount = 0;
  let canceled = false;
  const queryFn = ({ signal }) =>
    new Promise((_, reject) => {
      requestCount += 1;
      signal.addEventListener("abort", () => {
        canceled = true;
        reject(signal.reason);
      });
    });
  const before = workspaceCapabilities(organization, space);
  const observer = new QueryObserver(client, {
    queryKey: bindingKey,
    queryFn,
    enabled: canReadCloudBinding(before.organizationAdmin, false),
  });
  const stop = observer.subscribe(() => {});
  try {
    assert.equal(requestCount, 1);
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
    const known = canReadBinding && !!client.getQueryData(bindingKey);
    assert.equal(canReadBinding, false);
    assert.equal(known, false);
    observer.setOptions({
      queryKey: bindingKey,
      queryFn,
      enabled: canReadBinding,
      refetchOnWindowFocus: "always",
    });
    client.getQueryCache().onFocus();
    await Promise.resolve();
    assert.equal(requestCount, 1);
    assert.equal(canceled, true);
    for (const key of privateQueries)
      assert.equal(client.getQueryData(key), undefined);
    assert.deepEqual(
      client.getQueryData(["workspace", "design", "studio", "cards"]),
      ["card"],
    );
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
