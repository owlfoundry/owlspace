import { orgKey } from "../src/api/query-keys.ts";
import assert from "node:assert/strict";
import { test } from "node:test";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { createElement as h } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { MemoryRouter } from "react-router";
import { lifecycleHarness } from "./lifecycle-harness.mjs";

const scope = { org: "team", workspace: "studio" };
const workspace = {
  workspace_id: scope.workspace,
  lifecycle: "active",
  effective_role: "admin",
};
const org = {
  organization_id: scope.org,
  role: "admin",
  workspaces: [workspace],
};
const guide = /<svg viewBox="0 0 144 92" aria-hidden="true"/;

async function settings(t) {
  const { vite } = await lifecycleHarness(t);
  const client = new QueryClient({
    defaultOptions: { queries: { gcTime: Infinity } },
  });
  t.after(() => client.clear());
  const render = (component, props, path = "/") =>
    renderToStaticMarkup(
      h(
        QueryClientProvider,
        { client },
        h(MemoryRouter, { initialEntries: [path] }, h(component, props)),
      ),
    );
  return { client, render, load: (path) => vite.ssrLoadModule(`/src/${path}`) };
}

test("Automation guides require an eligible target; unavailable targets keep the Agents link", async (t) => {
  const { client, render, load } = await settings(t);
  const { Automation } = await load("pages/Automation.tsx");
  const { workspaceKey } = await load("api/workspace.ts");
  const { workspaceAgentsOptions } = await load("api/fleet.ts");
  const props = { org, workspace, tenancy: "single_organization" };
  const fleetKey = workspaceAgentsOptions(scope).queryKey;
  const localMachine = { machine_id: "local" };
  client.setQueryData(
    workspaceKey(scope, "automation", "list", { kind: "schedule" }),
    [],
  );
  client.setQueryData(
    workspaceKey(scope, "automation", "list", { kind: "event_trigger" }),
    [],
  );
  const target = {
    dispatch_eligible: true,
    credential_active: true,
    delivery_purposes: ["automation"],
  };
  const loading = render(Automation, props);
  assert.doesNotMatch(loading, guide);
  assert.doesNotMatch(loading, /View agents|Create schedule/);
  client.setQueryData(fleetKey, [
    {
      machine: localMachine,
      agents: [{ ...target, dispatch_eligible: false }],
    },
  ]);
  const unavailable = render(Automation, props);
  assert.match(unavailable, /href="\/studio\/agents"[^>]*>View agents/);
  assert.doesNotMatch(unavailable, /Create schedule/);
  assert.doesNotMatch(unavailable, guide);
  client.setQueryData(fleetKey, [{ machine: localMachine, agents: [target] }]);
  for (const [path, action] of [
    ["/", "Create schedule"],
    ["/?show=triggers", "Create event trigger"],
  ]) {
    const ready = render(Automation, props, path);
    assert.match(ready, guide);
    assert.equal(ready.split(action).length, 2);
    const viewer = render(
      Automation,
      { ...props, workspace: { ...workspace, effective_role: "viewer" } },
      path,
    );
    assert.doesNotMatch(viewer, guide);
    assert.doesNotMatch(
      viewer,
      /View agents|Create schedule|Create event trigger/,
    );
  }
});

test("Connection and access guides follow the current scope's create action", async (t) => {
  const { client, render, load } = await settings(t);
  const { Connectors } = await load("pages/Connectors.tsx");
  const { connectorListOptions } = await load("api/connectors.ts");
  const { Webhooks } = await load("pages/Webhooks.tsx");
  const { hookKey } = await load("pages/webhooks/model.ts");
  const { Credentials } = await load("pages/Credentials.tsx");
  client.setQueryData(
    connectorListOptions({ org: scope.org, scope: "personal" }).queryKey,
    { connectors: [] },
  );
  client.setQueryData(hookKey({ org: scope.org }, "list"), {
    webhooks: [],
    event_types: [],
  });
  client.setQueryData(orgKey(scope.org, "oauth-grants", "list"), []);
  client.setQueryData(orgKey(scope.org, "pat-credentials", "list"), {
    pats: [],
    pending_codes: [],
  });
  for (const [component, props, action] of [
    [Connectors, { account: "alex", scope: "personal" }, "Add connector"],
    [Webhooks, {}, "Create webhook"],
    [Credentials, { session: { account_id: "alex" } }, "Create credential"],
  ]) {
    const ready = render(component, { ...props, org });
    assert.match(ready, guide);
    assert.equal(ready.split(action).length, 2);
    const suspended = render(component, {
      ...props,
      org: { ...org, suspended: true },
    });
    assert.doesNotMatch(suspended, guide);
    assert.ok(!suspended.includes(action));
  }
});

test("Agent context offers local setup only on writable, empty workbenches", async (t) => {
  const { client, render, load } = await settings(t);
  const { instructionsQuery, memoriesQuery, skillsQuery } = await load(
    "api/agent-context.ts",
  );
  const target = { layer: "workspace", account: "alex", ...scope };
  const lock = { pending: false };
  for (const [name, query, data, action] of [
    [
      "Instructions",
      instructionsQuery,
      { items: [], max_items: 10, max_total_chars: 5000, total_chars: 0 },
      "New instruction",
    ],
    ["Memory", memoriesQuery, [], "Create MEMORY.md"],
    ["Skills", skillsQuery, [], "New skill"],
  ]) {
    const component = (await load(`pages/context/${name}.tsx`))[name];
    const props = { target, lock, canWrite: true };
    assert.doesNotMatch(render(component, props), guide);
    client.setQueryData(query(target).queryKey, data);
    const ready = render(component, props);
    assert.match(ready, guide);
    assert.ok(ready.includes(action));
    const viewer = render(component, { ...props, canWrite: false });
    assert.doesNotMatch(viewer, guide);
    assert.ok(!viewer.includes(action));
    assert.match(viewer, /Inherited/);
  }
});
