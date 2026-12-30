import { accountKey } from "../src/api/query-keys.ts";
import assert from "node:assert/strict";
import { test } from "node:test";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { setTimeout as delay } from "node:timers/promises";
import { URL } from "node:url";
import { act, createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { MemoryRouter } from "react-router";
import { lifecycleHarness } from "./lifecycle-harness.mjs";
import { createTestDom } from "./test-dom.mjs";

const scope = { org: "team", workspace: "studio" };
test("Card folder failures show the reason and target the executing Agent's Machine", async (t) => {
  const { vite } = await lifecycleHarness(t);
  const { CardInspector } = await vite.ssrLoadModule(
    "/src/pages/boards/CardInspector.tsx",
  );
  const { workspaceMachineOptions } =
    await vite.ssrLoadModule("/src/api/fleet.ts");
  const client = new QueryClient();
  t.after(() => client.clear());
  client.setQueryData(
    accountKey("capabilities", "discovery", { epoch: 0, authenticated: true }),
    {
      tenancy_mode: "single_organization",
    },
  );
  client.setQueryData(workspaceMachineOptions(scope).queryKey, [
    { machine_id: "wrong-machine", kind: "local_daemon", name: "Other" },
    {
      machine_id: "right-machine",
      kind: "local_daemon",
      name: "Executor",
      owned_by_me: true,
    },
  ]);
  const card = {
    id: "card",
    card_number: 7,
    title: "Work",
    description: "",
    category: "blocked",
    priority: "medium",
    revision: 3,
    linked_discussions: [],
    linked_comments: [],
    prerequisite_ids: [],
    label_ids: [],
    assignee_principal_ids: ["other-agent", "executor"],
    execution_agent_id: "executor",
  };
  const props = {
    scope,
    account: "alex",
    board: { id: "board", name: "Board" },
    columns: [],
    cards: [card],
    labels: [],
    milestones: [],
    writable: false,
    canManage: false,
    back() {},
    refresh: async () => {},
    cardLink: () => "/cards/card",
    openCard() {},
    people: {
      members: [],
      roster: [],
      agents: [
        {
          agent_id: "other-agent",
          machine_id: "wrong-machine",
          name: "Another agent",
        },
        {
          agent_id: "executor",
          machine_id: "right-machine",
          name: "Executing agent",
        },
      ],
    },
  };
  const render = (gate, cardPatch = {}) =>
    renderToStaticMarkup(
      createElement(
        QueryClientProvider,
        { client },
        createElement(
          MemoryRouter,
          null,
          createElement(CardInspector, {
            ...props,
            card: { ...card, ...cardPatch, blocking_gate: gate },
          }),
        ),
      ),
    );
  const postClaim = {
    system_opened: false,
    opened_by_principal_id: "executor",
  };
  const unsupported = render({
    ...postClaim,
    reason: "multi_root_unsupported",
  });
  assert.match(unsupported, /cannot use multiple folders/);
  assert.doesNotMatch(unsupported, />multi_root_unsupported</);
  const reason = "folders_unavailable";
  for (const gate of [
    { ...postClaim, reason },
    { system_opened: true, reason },
  ]) {
    const html = render(gate);
    assert.match(html, /An Agent folder is unavailable/);
    assert.match(html, /machine=right-machine/);
    assert.doesNotMatch(html, /machine=wrong-machine/);
  }
  const unknown = render({
    system_opened: false,
    opened_by_principal_id: "inactive",
    reason,
  });
  assert.match(unknown, /An Agent folder is unavailable/);
  assert.doesNotMatch(unknown, /machine=/);
});

test("single-Agent refresh preserves only same-revision edits, and Discard restores saved folders", async (t) => {
  const dom = createTestDom();
  const path = { ...scope, machine: "local", agent: "agent" };
  const directories = [{ path: "/remote", name: "Remote selection" }];
  let source = {
    agent_id: path.agent,
    name: "Local Agent",
    workspace_folders: ["/missing"],
    folders_revision: 12,
    stale_folders: ["/missing"],
    max_folders: 64,
  };
  const writes = [];
  const { vite, root } = await lifecycleHarness(
    t,
    {
      HTMLElement: dom.HTMLElement,
      navigator: { platform: "Linux" },
      fetch: async (request) => {
        const url = new URL(request.url);
        if (url.pathname.endsWith("/auth/session")) {
          return globalThis.Response.json({
            account_id: "owner",
            csrf_token: "fixture",
            organizations: [],
          });
        }
        assert.ok(url.pathname.endsWith("/agent-folders"), url.pathname);
        if (request.method === "PUT") {
          writes.push(await request.json());
          return globalThis.Response.json(
            {
              applied: false,
              targets: [
                {
                  agent_id: path.agent,
                  status: "conflict",
                  folders_revision: source.folders_revision,
                },
              ],
            },
            { status: 409 },
          );
        }
        return globalThis.Response.json({
          inventory: { directories, suggestions: [] },
          agents: [source],
        });
      },
    },
    { dom },
  );
  const { queryClient } = await vite.ssrLoadModule("/src/api/session.ts");
  const { AgentFoldersSettings } = await vite.ssrLoadModule(
    "/src/pages/fleet/AgentFoldersSettings.tsx",
  );
  const btn = (text) =>
    dom.findAll(
      dom.container,
      (el) => el.tagName === "BUTTON" && el.textContent === text,
    )[0];
  const click = async (text) => {
    const button = btn(text);
    assert.ok(button, `missing button: ${text}`);
    await act(async () => {
      dom.reactProps(button).onClick();
    });
  };
  const waitFor = async (predicate) => {
    for (let i = 0; i < 40 && !predicate(); i += 1) await act(() => delay(10));
    assert.ok(predicate(), dom.container.textContent);
  };
  const repair = () =>
    dom.container.textContent.includes("reselect or remove missing folders");
  const conflict = () =>
    dom.container.textContent.includes("Changed elsewhere");
  const save = () => click("Save folders");
  const refresh = () => click("Refresh folder inventory");
  const discard = () => click("Discard changes");
  const remove = () => click("Remove");

  try {
    await act(() =>
      root.render(
        createElement(
          QueryClientProvider,
          { client: queryClient },
          createElement(AgentFoldersSettings, {
            path,
            agent: source,
            edit: true,
          }),
        ),
      ),
    );
    await waitFor(repair);
    await remove();
    assert.equal(repair(), false);
    await save();
    await waitFor(conflict);
    assert.equal(writes[0].targets[0].expected_folders_revision, 12);
    await refresh();
    await waitFor(() => !conflict());
    assert.ok(btn("Save folders"), "same revision preserves the draft");
    assert.equal(repair(), false);
    await save();
    await waitFor(conflict);
    await discard();
    assert.equal(conflict(), false);
    assert.equal(repair(), true);
    assert.equal(btn("Save folders"), undefined);

    await remove();
    source = {
      ...source,
      workspace_folders: ["/remote"],
      stale_folders: [],
      folders_revision: 13,
    };
    await save();
    await waitFor(conflict);
    assert.deepEqual(writes[2], {
      folders: [],
      targets: [{ agent_id: path.agent, expected_folders_revision: 12 }],
    });
    await refresh();
    await waitFor(() => !conflict());
    assert.equal(
      btn("Save folders"),
      undefined,
      "a revision conflict must discard the stale draft",
    );
    assert.equal(repair(), false);
    assert.ok(btn("Remove"), "the refreshed remote selection is displayed");
  } finally {
    await act(() => root.unmount());
    queryClient.clear();
  }
});

test("Agent folder hints refresh only the targeted Workspace and authority changes purge its private folders", async (t) => {
  const { vite } = await lifecycleHarness(t);
  const { agentFoldersOptions } = await vite.ssrLoadModule(
    "/src/api/agent-folders.ts",
  );
  const { refreshWorkspaceQueries } = await vite.ssrLoadModule(
    "/src/api/realtime-policy.ts",
  );
  const { clearRuntimeAuthorityCache, queryAuthorityScope } =
    await vite.ssrLoadModule("/src/api/runtime-authority.ts");
  const { orgKey, workspaceKey } = await vite.ssrLoadModule(
    "/src/api/query-keys.ts",
  );
  const lab = { ...scope, workspace: "lab" };
  const foreign = { ...scope, org: "other" };
  const folders = (place, machine = "machine") =>
    agentFoldersOptions({ ...place, machine });
  const here = folders(scope);
  const peer = folders(scope, "other-machine");
  const elsewhere = folders(lab);
  const otherOrg = folders(foreign);
  const machines = workspaceKey(scope, "workspace-machines", "list");
  const cloud = orgKey(scope.org, "cloud-connections", "list");
  const cards = workspaceKey(scope, "cards", "all", { includeArchived: false });
  const client = new QueryClient();
  t.after(() => client.clear());
  const privateKeys = [here.queryKey, peer.queryKey];
  const otherKeys = [elsewhere.queryKey, otherOrg.queryKey];
  const all = [...privateKeys, ...otherKeys, machines, cloud, cards];
  const snapshot = { target: "/private/root" };
  assert.deepEqual(queryAuthorityScope(here.queryKey), scope);
  assert.notDeepEqual(here.queryKey, peer.queryKey);

  for (const [topic, affected] of [
    ["fleet", [...privateKeys, machines, cloud]],
    ["agent-folders", privateKeys],
    ["channels", [cards]],
  ]) {
    for (const key of all) client.setQueryData(key, snapshot);
    await refreshWorkspaceQueries(client, scope, topic);
    for (const key of all)
      assert.equal(
        client.getQueryState(key).isInvalidated,
        affected.includes(key),
        `${topic}: ${JSON.stringify(key)}`,
      );
  }

  const started = Promise.withResolvers();
  const reading = client.fetchQuery({
    ...here,
    queryFn: ({ signal }) =>
      new Promise((_resolve, reject) => {
        signal.addEventListener("abort", () => reject(signal.reason), {
          once: true,
        });
        started.resolve(signal);
      }),
  });
  const canceled = assert.rejects(reading);
  const signal = await started.promise;
  clearRuntimeAuthorityCache(client, [scope]);
  await canceled;
  assert.equal(signal.aborted, true);
  for (const key of [...privateKeys, machines])
    assert.equal(client.getQueryState(key), undefined);
  for (const key of [...otherKeys, cloud, cards])
    assert.deepEqual(client.getQueryData(key), snapshot);
  clearRuntimeAuthorityCache(client, [{ ...scope, accessLost: true }]);
  assert.equal(client.getQueryData(cards), undefined);
  assert.deepEqual(client.getQueryData(elsewhere.queryKey), snapshot);
  assert.deepEqual(client.getQueryData(cloud), snapshot);
  clearRuntimeAuthorityCache(client, [{ org: scope.org, accessLost: true }]);
  assert.equal(client.getQueryData(elsewhere.queryKey), undefined);
  assert.equal(client.getQueryData(cloud), undefined);
  assert.deepEqual(client.getQueryData(otherOrg.queryKey), snapshot);
});
