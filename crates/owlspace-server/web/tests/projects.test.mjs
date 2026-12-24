import assert from "node:assert/strict";
import { test } from "node:test";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { MemoryRouter } from "react-router";
import { lifecycleHarness } from "./lifecycle-harness.mjs";

const scope = { org: "team", workspace: "studio" };
const workspace = "/api/browser/organizations/team/workspaces/studio";

test("Create and use retries the binding without posting a second project", async (t) => {
  const received = [];
  const { vite } = await lifecycleHarness(t, {
    fetch: async (request) => {
      const { pathname } = new globalThis.URL(request.url);
      if (pathname.endsWith("/auth/session"))
        return globalThis.Response.json({
          account_id: "alex",
          csrf_token: "proof",
          organizations: [],
        });
      received.push([request.method, pathname, await request.json()]);
      if (pathname.endsWith("/projects"))
        return globalThis.Response.json(
          { project_id: "created", name: "Combined" },
          { status: 201 },
        );
      return new globalThis.Response(null, {
        status: received.length === 2 ? 409 : 204,
      });
    },
  });
  const { projectCreation } = await vite.ssrLoadModule("/src/api/projects.ts");
  const { api, ensureOk, queryClient } = await vite.ssrLoadModule(
    "/src/api/session.ts",
  );
  t.after(() => queryClient.clear());
  const submit = projectCreation(scope);
  const created = [];
  const onCreated = (project) => created.push(project.project_id);
  const binding = async (id) =>
    ensureOk(
      (
        await api.PUT(
          "/api/browser/organizations/{org}/workspaces/{workspace}/default-project",
          { params: { path: scope }, body: { default_project_id: id } },
        )
      ).response,
    );
  const body = {
    name: "Combined",
    machine_id: "machine",
    roots: [
      { path: "/work/frontend", primary: true },
      { path: "/work/backend", primary: false },
    ],
  };
  await assert.rejects(submit(body, onCreated, binding), { status: 409 });
  assert.deepEqual(created, ["created"]);
  await submit(body, onCreated, binding);
  assert.deepEqual(created, ["created"]);
  assert.deepEqual(received, [
    ["POST", `${workspace}/projects`, body],
    ["PUT", `${workspace}/default-project`, { default_project_id: "created" }],
    ["PUT", `${workspace}/default-project`, { default_project_id: "created" }],
  ]);
});

test("Card project failures show the reason and target the executing Agent's Machine", async (t) => {
  const { vite } = await lifecycleHarness(t);
  const { CardInspector } = await vite.ssrLoadModule(
    "/src/pages/boards/CardInspector.tsx",
  );
  const { projectsOptions, workspaceMachineOptions } = await vite.ssrLoadModule(
    "/src/api/projects.ts",
  );
  const client = new QueryClient();
  t.after(() => client.clear());
  client.setQueryData(["capabilities", 0, true], {
    tenancy_mode: "single_organization",
  });
  client.setQueryData(projectsOptions(scope).queryKey, {
    projects: [{ project_id: "project", name: "Project" }],
  });
  client.setQueryData(workspaceMachineOptions(scope).queryKey, [
    { machine_id: "wrong-machine", kind: "local_daemon", name: "Other" },
    { machine_id: "right-machine", kind: "local_daemon", name: "Executor" },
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
    project_id: "project",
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
  assert.match(unsupported, /class="project-failure"/);
  assert.doesNotMatch(unsupported, />multi_root_unsupported</);
  const reason = "project_roots_unavailable";
  for (const gate of [
    { ...postClaim, reason },
    { system_opened: true, reason },
  ]) {
    const html = render(gate);
    assert.match(html, /Not all project folders are available/);
    assert.match(html, /machine=right-machine/);
    assert.doesNotMatch(html, /machine=wrong-machine/);
  }
  const unknown = render({
    system_opened: false,
    opened_by_principal_id: "inactive",
    reason,
  });
  assert.match(unknown, /Not all project folders are available/);
  assert.doesNotMatch(unknown, /machine=/);
});
