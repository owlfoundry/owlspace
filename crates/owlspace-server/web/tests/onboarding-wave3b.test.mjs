import assert from "node:assert/strict";
import { test } from "node:test";
import { URL } from "node:url";
import { setTimeout as delay } from "node:timers/promises";
import { QueryClientProvider } from "@tanstack/react-query";
import { act, createElement as h } from "react";
import { MemoryRouter } from "react-router";
import { lifecycleHarness } from "./lifecycle-harness.mjs";
import { createTestDom } from "./test-dom.mjs";
import {
  autoConnectStage,
  canAutoConnect,
} from "../src/pages/fleet/auto-connect.ts";
import { inheritedProject } from "../src/components/onboarding-project.ts";

const { Response } = globalThis;
const scope = { org: "test-org", workspace: "test-workspace" };
const path = { ...scope, machine: "owned-machine" };
const expires_at = "2035-01-01T00:00:00Z";
const runtime = (harness) => ({
  harness,
  version: "1.0",
  available_channels: [],
});
const active = (agent_id, harness = "claude") => ({
  agent_id,
  name: harness,
  credential_active: true,
  presence: "online",
  observed_runtime_state: {
    effective: { harness },
    reported_at: "2026-12-28T10:00:00Z",
  },
  dm_eligible: true,
  response_eligible: true,
});

function byText(dom, tag, text) {
  return dom.findAll(
    dom.container,
    (el) => el.tagName === tag && el.textContent === text,
  )[0];
}
async function waitFor(check, detail = () => "expected state did not render") {
  for (let i = 0; i < 80; i++) {
    if (check()) return;
    await act(() => delay(15));
  }
  assert.ok(check(), detail());
}
async function click(dom, name) {
  const button = byText(dom, "BUTTON", name);
  assert.ok(button, name);
  assert.equal(!!button.disabled, false, name);
  await act(async () => {
    dom.reactProps(button).onClick();
  });
}

async function chooseProject(dom, name) {
  const findLabel = () =>
    dom.findAll(
      dom.container,
      (el) => el.tagName === "LABEL" && el.textContent.startsWith(name),
    )[0];
  await waitFor(
    findLabel,
    () => `${name} not found in ${dom.container.textContent}`,
  );
  const label = findLabel();
  const [radio] = dom.findAll(
    label,
    (el) => el.tagName === "INPUT" && el.type === "radio",
  );
  assert.ok(radio, name);
  await act(() => dom.reactProps(radio).onChange());
}

function mockApi(handler) {
  return async (request) => {
    const url = new URL(request.url);
    if (url.pathname.endsWith("/auth/session"))
      return Response.json({
        account_id: "me",
        csrf_token: "fake",
        organizations: [],
      });
    if (url.pathname.endsWith("/capabilities")) return Response.json({});
    return handler(url.pathname, request);
  };
}

test("Auto-connect requires owner and supported detection; every readiness fact is fail-closed", () => {
  assert.equal(canAutoConnect(true, "claude"), true);
  assert.equal(canAutoConnect(false, "claude"), false);
  assert.equal(canAutoConnect(true, "exec"), false);
  const agent = active("id");
  const stage = (change, deadline = expires_at) =>
    autoConnectStage(
      "claude",
      { ...agent, ...change },
      deadline,
      false,
      Date.parse("2027-01-01"),
    );
  assert.equal(stage({}), "ready");
  const observed = {
    ...agent,
    observed_runtime_state: {
      effective: { harness: "claude", channel: "interactive-pty" },
    },
  };
  assert.equal(
    autoConnectStage(
      "claude",
      observed,
      expires_at,
      false,
      0,
      "headless-stream",
    ),
    "configuring",
  );
  for (const change of [
    { credential_active: false },
    { presence: "offline" },
    { presence: "busy" },
    { observed_runtime_state: undefined },
    { observed_runtime_state: active("id", "codex").observed_runtime_state },
    { dm_eligible: false },
    { response_eligible: false },
    { response_eligible: undefined },
  ])
    assert.notEqual(stage(change), "ready");
  assert.equal(stage({ credential_active: false }, "2026-01-01"), "failed");
});

test("RegisterAgent reuses the detected-runtime picker, keeps per-Agent settings separate and retries partial failures without editing the DM", async (t) => {
  const dom = createTestDom();
  const issued = [];
  const agents = [];
  const patches = [];
  const opened = [];
  const writes = [];
  const slowClaude = Promise.withResolvers();
  const dm = { id: "dm", revision: 4, project_id: null };
  const project = {
    project_id: "studio",
    name: "Studio",
    roots: [{ root_id: "root", match_name: "studio" }],
    primary_root_id: "root",
  };
  const { vite, root } = await lifecycleHarness(
    t,
    {
      HTMLElement: dom.HTMLElement,
      localStorage: {
        getItem: () => null,
        setItem: (key) => writes.push(key),
      },
      fetch: mockApi(async (url, request) => {
        if (url.endsWith("/agents/auto-connect")) {
          const input = await request.json();
          issued.push(input);
          const {
            agent: { agent_id },
            harness,
          } = input;
          if (harness === "claude") await slowClaude.promise;
          if (
            harness === "codex" &&
            issued.filter((entry) => entry.harness === "codex").length === 1
          )
            return new Response(null, { status: 503 });
          agents.push(active(agent_id, harness));
          return Response.json({ agent_id, expires_at });
        }
        if (url.endsWith("/owned-machine")) return Response.json({ agents });
        if (url.endsWith("/projects"))
          return Response.json({ projects: [project] });
        if (url.endsWith("/project-directories"))
          return Response.json({
            directories: [],
            mappings: [],
            projects: [
              {
                project_id: "studio",
                roots: [
                  {
                    root_id: "root",
                    resolution: { status: "mapped", path: "/synthetic/studio" },
                  },
                ],
              },
            ],
          });
        if (url.includes("/agent-dms/")) return Response.json(dm);
        if (url.endsWith("/channels/dm")) {
          if (request.method === "PATCH") patches.push(await request.json());
          return Response.json(dm);
        }
        return Response.json([]);
      }),
    },
    { dom },
  );
  const { RegisterAgent } = await vite.ssrLoadModule(
    "/src/pages/fleet/Agents.tsx",
  );
  const { queryClient, revalidateSession } = await vite.ssrLoadModule(
    "/src/api/session.ts",
  );
  await revalidateSession();
  try {
    await act(() =>
      root.render(
        h(
          QueryClientProvider,
          { client: queryClient },
          h(RegisterAgent, {
            path,
            machine: "Studio laptop",
            observed: {
              harnesses: [runtime("claude"), runtime("codex"), runtime("exec")],
            },
            close: () => {},
            refresh: () => {},
            autoConnect: {
              owned: true,
              onConversation: (id) => opened.push(id),
              agentManagementHref: (id) => `/agents?agent=${id}`,
            },
          }),
        ),
      ),
    );
    const boxes = dom.findAll(
      dom.container,
      (el) => el.tagName === "INPUT" && el.type === "checkbox" && !el.name,
    );
    assert.equal(boxes.length, 3);
    assert.equal(dom.reactProps(boxes[2]).disabled, true);
    assert.equal(dom.reactProps(boxes[2]).checked, false);
    await click(dom, "Configure 2 selected");
    await waitFor(
      () => byText(dom, "BUTTON", "Add and continue"),
      () => dom.container.textContent,
    );
    const grants = dom.findAll(
      dom.container,
      (el) => el.tagName === "INPUT" && el.type === "checkbox",
    );
    assert.equal(grants.length, 4);
    assert.ok(grants.every((el) => dom.reactProps(el).checked));
    assert.ok(byText(dom, "BUTTON", "Add and continue").disabled);
    await act(() =>
      dom.reactProps(grants[2]).onChange({ currentTarget: { checked: false } }),
    );
    await waitFor(() => dom.container.textContent.includes("Studio"));
    await chooseProject(dom, "Studio");
    await click(dom, "Add and continue");
    await chooseProject(dom, "Skip choosing a project");
    await click(dom, "Add and continue");
    await waitFor(() => byText(dom, "BUTTON", "Retry"));
    assert.match(dom.container.textContent, /Connection summary/);
    assert.match(dom.container.textContent, /Registering/);
    assert.match(dom.container.textContent, /could not confirm/);
    assert.deepEqual(agents, [], "Codex completed before Claude returned");
    assert.deepEqual(issued.map(({ harness }) => harness).sort(), [
      "claude",
      "codex",
    ]);
    const claude = issued.find(({ harness }) => harness === "claude");
    const codexSetup = issued.find(({ harness }) => harness === "codex");
    assert.deepEqual(claude.agent.permissions, ["read", "write", "dispatch"]);
    assert.equal(claude.default_project_id, "studio");
    assert.deepEqual(codexSetup.agent.permissions, [
      "read",
      "write",
      "automation_write",
      "dispatch",
    ]);
    assert.equal(codexSetup.default_project_id, null);
    await act(() => slowClaude.resolve());
    await click(dom, "Retry");
    await act(() =>
      queryClient.invalidateQueries({ queryKey: ["machine-binding"] }),
    );
    await waitFor(
      () =>
        dom.findAll(
          dom.container,
          (el) =>
            el.tagName === "BUTTON" && el.textContent === "Start conversation",
        ).length === 2,
    );
    const codex = agents.find(({ name }) => name === "codex");
    const firstCodex = issued.find(({ harness }) => harness === "codex");
    assert.deepEqual(
      issued.filter(({ harness }) => harness === "codex"),
      [firstCodex, firstCodex],
    );
    const { preferenceKey } = await vite.ssrLoadModule(
      "/src/pages/fleet/AgentSetupFields.tsx",
    );
    assert.deepEqual(writes, [preferenceKey("me", path, "claude", "")]);
    codex.presence = "offline";
    await act(() =>
      queryClient.invalidateQueries({ queryKey: ["machine-binding"] }),
    );
    await waitFor(
      () =>
        dom.findAll(
          dom.container,
          (el) =>
            el.tagName === "BUTTON" && el.textContent === "Start conversation",
        ).length === 1,
    );
    assert.ok(
      dom.findAll(
        dom.container,
        (el) =>
          el.tagName === "A" &&
          el.textContent === "Agent details" &&
          el.getAttribute("href") ===
            `/agents?agent=${firstCodex.agent.agent_id}`,
      ).length === 1,
    );
    assert.equal(byText(dom, "BUTTON", "Retry"), undefined);
    agents.splice(agents.indexOf(codex), 1);
    await act(() =>
      queryClient.invalidateQueries({ queryKey: ["machine-binding"] }),
    );
    await waitFor(() => /Agent removed/.test(dom.container.textContent));
    assert.equal(byText(dom, "BUTTON", "Retry"), undefined);
    assert.equal(issued.length, 3);
    assert.equal(opened.length, 0);
    await click(dom, "Start conversation");
    await waitFor(() => opened.length === 1);
    assert.deepEqual(opened, ["dm"]);
    assert.deepEqual(
      patches,
      [],
      "the initial Agent project does not mutate the DM",
    );
  } finally {
    slowClaude.resolve();
    await act(() => root.unmount());
    queryClient.clear();
  }
});

test("An unchanged Machine snapshot does not delay expiry and a renewal 409 retries the same intent", async (t) => {
  const dom = createTestDom();
  const issued = [];
  let reads = 0;
  const { vite, root } = await lifecycleHarness(
    t,
    {
      fetch: mockApi(async (url, request) => {
        if (url.endsWith("/agents/auto-connect")) {
          const input = await request.json();
          issued.push(input);
          if (issued.length === 2) return new Response(null, { status: 409 });
          return Response.json({
            agent_id: input.agent.agent_id,
            expires_at:
              issued.length === 1
                ? new Date(Date.now() + 450).toISOString()
                : expires_at,
          });
        }
        if (url.endsWith("/owned-machine")) {
          reads++;
          return Response.json({
            agents: issued.length
              ? [
                  {
                    ...active(issued[0].agent.agent_id),
                    credential_active: false,
                  },
                ]
              : [],
          });
        }
        if (url.endsWith("/projects")) return Response.json({ projects: [] });
        return Response.json({ directories: [], mappings: [], projects: [] });
      }),
    },
    { dom },
  );
  const { queryClient, revalidateSession } = await vite.ssrLoadModule(
    "/src/api/session.ts",
  );
  await revalidateSession();
  const { AutoConnectPicker } = await vite.ssrLoadModule(
    "/src/pages/fleet/AutoConnectPicker.tsx",
  );
  try {
    await act(() =>
      root.render(
        h(
          QueryClientProvider,
          { client: queryClient },
          h(AutoConnectPicker, {
            path,
            detected: [runtime("claude")],
            owned: true,
            attached: true,
            ensureAttached: async () => {},
            refresh: () => {},
            agentManagementHref: (id) => `/agents?agent=${id}`,
          }),
        ),
      ),
    );
    await click(dom, "Configure 1 selected");
    await chooseProject(dom, "Skip choosing a project");
    await click(dom, "Add and continue");
    await waitFor(
      () =>
        reads > 0 && dom.container.textContent.includes("Waiting for Machine"),
    );
    const initialReads = reads;
    await waitFor(() => byText(dom, "BUTTON", "Retry"));
    assert.equal(
      reads,
      initialReads,
      "retry appears before the next binding poll",
    );
    await click(dom, "Retry");
    await waitFor(() => issued.length === 2);
    assert.notEqual(issued[1].intent_id, issued[0].intent_id);
    assert.deepEqual(issued[1], {
      ...issued[0],
      intent_id: issued[1].intent_id,
      renewal_of: issued[0].intent_id,
    });
    await waitFor(() => byText(dom, "BUTTON", "Retry"));
    assert.equal(
      byText(dom, "A", "Agent details").getAttribute("href"),
      `/agents?agent=${issued[0].agent.agent_id}`,
    );
    await click(dom, "Retry");
    await waitFor(() => issued.length === 3);
    assert.deepEqual(issued[2], issued[1]);
  } finally {
    await act(() => root.unmount());
    queryClient.clear();
  }
});

test("Agent setup distinguishes same-name suggestions and lets a rejected folder import be renamed", async (t) => {
  const dom = createTestDom();
  const directories = [
    { name: "studio", path: "/synthetic/team-a/studio" },
    { name: "studio", path: "/synthetic/team-b/studio" },
    { name: "shared", path: "/synthetic/shared" },
  ];
  const creates = [];
  const issued = [];
  const writes = [];
  const { vite, root } = await lifecycleHarness(
    t,
    {
      HTMLElement: dom.HTMLElement,
      localStorage: {
        getItem: () => null,
        setItem: (key) => writes.push(key),
      },
      fetch: mockApi(async (url, request) => {
        if (url.endsWith("/project-directories"))
          return Response.json({
            directories,
            projects: [],
            mappings: [],
            suggestions: [
              { harness: "claude", roots: [0] },
              { harness: "claude", roots: [1] },
            ],
          });
        if (url.endsWith("/projects") && request.method === "POST") {
          const input = await request.json();
          creates.push(input);
          if (creates.length <= 2)
            return new Response(null, {
              status: creates.length === 1 ? 409 : 503,
            });
          return Response.json({ project_id: "new-project", name: input.name });
        }
        if (url.endsWith("/projects")) return Response.json({ projects: [] });
        if (url.endsWith("/auto-connect")) {
          issued.push(await request.json());
          return Response.json({ expires_at });
        }
        return Response.json({ agents: [] });
      }),
    },
    { dom },
  );
  const { AutoConnectPicker } = await vite.ssrLoadModule(
    "/src/pages/fleet/AutoConnectPicker.tsx",
  );
  const { queryClient, revalidateSession } = await vite.ssrLoadModule(
    "/src/api/session.ts",
  );
  await revalidateSession();
  try {
    await act(() =>
      root.render(
        h(
          QueryClientProvider,
          { client: queryClient },
          h(AutoConnectPicker, {
            path,
            detected: [
              { harness: "claude", available_channels: ["interactive-pty"] },
            ],
            owned: true,
            attached: true,
            ensureAttached: async () => {},
            refresh: () => {},
          }),
        ),
      ),
    );
    assert.match(dom.container.textContent, /Step 1 of 3/);
    await click(dom, "Configure 1 selected");
    const choice = (tag, type, text) =>
      dom
        .findAll(
          dom.container,
          (el) => el.tagName === "LABEL" && el.textContent.includes(text),
        )
        .flatMap((label) =>
          dom.findAll(label, (el) => el.tagName === tag && el.type === type),
        )[0];
    await waitFor(() => choice("INPUT", "radio", directories[1].path));
    assert.notEqual(
      choice("INPUT", "radio", directories[0].path),
      choice("INPUT", "radio", directories[1].path),
    );
    await act(() =>
      dom.reactProps(choice("INPUT", "radio", directories[1].path)).onChange(),
    );
    const extra = choice("INPUT", "checkbox", directories[2].path);
    await act(() =>
      dom.reactProps(extra).onChange({ currentTarget: { checked: true } }),
    );
    const selected = dom.findAll(
      dom.container,
      (el) =>
        el.tagName === "FIELDSET" &&
        el.textContent.startsWith("Selected folders"),
    )[0];
    assert.match(
      selected.textContent,
      /team-b\/studioPrimary.*synthetic\/shared/,
    );
    assert.doesNotMatch(
      dom.container.textContent,
      /Use a separate OwlSpace directory/,
    );
    await click(dom, "Add and continue");
    await waitFor(() =>
      /A project with this name already exists/.test(dom.container.textContent),
    );
    assert.match(dom.container.textContent, /Step 2 of 3/);
    assert.equal(issued.length, 0);
    const [name] = dom.findAll(selected, (el) => el.tagName === "INPUT");
    await act(() =>
      dom
        .reactProps(name)
        .onChange({ currentTarget: { value: "Team B Studio" } }),
    );
    await click(dom, "Add and continue");
    await waitFor(() => byText(dom, "BUTTON", "Retry"));
    assert.equal(issued.length, 0, "the 503 occurred before any Agent POST");
    await click(dom, "Retry");
    const { preferenceKey } = await vite.ssrLoadModule(
      "/src/pages/fleet/AgentSetupFields.tsx",
    );
    await waitFor(() => writes.length === 1);
    assert.deepEqual(writes, [
      preferenceKey("me", path, "claude", "interactive-pty"),
    ]);
    assert.deepEqual(
      creates.map(({ name }) => name),
      ["studio", "Team B Studio", "Team B Studio"],
    );
    assert.deepEqual(creates.at(-1).roots, [
      { path: directories[1].path, primary: true },
      { path: directories[2].path, primary: false },
    ]);
    assert.equal(issued[0].default_project_id, "new-project");
    assert.equal(issued[0].runtime_config.channel, "interactive-pty");
  } finally {
    await act(() => root.unmount());
    queryClient.clear();
  }
});

test("Agent details preserves ordered roots and lets a conflicting project be renamed", async (t) => {
  const dom = createTestDom();
  const directories = [
    { name: "studio", path: "/synthetic/studio" },
    { name: "shared", path: "/synthetic/shared" },
  ];
  const creates = [];
  const saves = [];
  let refreshed = false;
  const { vite, root } = await lifecycleHarness(
    t,
    {
      HTMLElement: dom.HTMLElement,
      fetch: mockApi(async (url, request) => {
        if (url.endsWith("/project-directories"))
          return Response.json({
            directories,
            projects: [],
            mappings: [],
            suggestions: [{ harness: "codex", roots: [0, 1] }],
          });
        if (url.endsWith("/projects") && request.method === "POST") {
          creates.push(await request.json());
          return creates.length === 1
            ? new Response(null, { status: 409 })
            : Response.json({ project_id: "new-project", name: "My Studio" });
        }
        if (url.endsWith("/default-project") && request.method === "PUT") {
          saves.push(await request.json());
          return new Response(null, { status: 204 });
        }
        return Response.json({ projects: [] });
      }),
    },
    { dom },
  );
  const { AgentDefaultProject } = await vite.ssrLoadModule(
    "/src/pages/fleet/Runtime.tsx",
  );
  const { queryClient, revalidateSession } = await vite.ssrLoadModule(
    "/src/api/session.ts",
  );
  await revalidateSession();
  try {
    await act(() =>
      root.render(
        h(
          QueryClientProvider,
          { client: queryClient },
          h(AgentDefaultProject, {
            path: { ...path, agent: "codex-agent" },
            agent: {
              ...active("codex-agent", "codex"),
              default_project_id: "old-project",
            },
            edit: true,
            owner: true,
            refresh: async () => {
              refreshed = true;
            },
          }),
        ),
      ),
    );
    await chooseProject(dom, "studio");
    const [selected] = dom.findAll(
      dom.container,
      (el) =>
        el.tagName === "FIELDSET" &&
        el.textContent.startsWith("Selected folders"),
    );
    assert.match(
      selected.textContent,
      /synthetic\/studioPrimary.*synthetic\/shared/,
    );
    await click(dom, "Save working project");
    await waitFor(() =>
      /A project with this name already exists/.test(dom.container.textContent),
    );
    assert.deepEqual(
      saves,
      [],
      "project conflict does not attempt to bind the Agent",
    );
    const [name] = dom.findAll(selected, (el) => el.tagName === "INPUT");
    await act(() =>
      dom.reactProps(name).onChange({ currentTarget: { value: "My Studio" } }),
    );
    await click(dom, "Save working project");
    await waitFor(() => refreshed);
    assert.deepEqual(creates[1].roots, [
      { path: directories[0].path, primary: true },
      { path: directories[1].path, primary: false },
    ]);
    assert.equal(creates[1].name, "My Studio");
    assert.deepEqual(saves, [
      {
        expected_default_project_id: "old-project",
        default_project_id: "new-project",
      },
    ]);
  } finally {
    await act(() => root.unmount());
    queryClient.clear();
  }
});

test("a rejected submission can be edited, and removing its unclaimed registration stops polling", async (t) => {
  const dom = createTestDom();
  const issued = [];
  let agents = [];
  let reads = 0;
  const { vite, root } = await lifecycleHarness(
    t,
    {
      fetch: mockApi(async (url, request) => {
        if (url.endsWith("/auto-connect")) {
          const input = await request.json();
          issued.push(input);
          if (issued.length === 1) return new Response(null, { status: 422 });
          return Response.json({ agent_id: input.agent.agent_id, expires_at });
        }
        if (url.endsWith("/owned-machine")) {
          reads++;
          return Response.json({ agents });
        }
        if (url.endsWith("/projects")) return Response.json({ projects: [] });
        return Response.json({ directories: [], mappings: [], projects: [] });
      }),
    },
    { dom },
  );
  const { AutoConnectPicker } = await vite.ssrLoadModule(
    "/src/pages/fleet/AutoConnectPicker.tsx",
  );
  const { queryClient, revalidateSession } = await vite.ssrLoadModule(
    "/src/api/session.ts",
  );
  await revalidateSession();
  try {
    await act(() =>
      root.render(
        h(
          QueryClientProvider,
          { client: queryClient },
          h(AutoConnectPicker, {
            path,
            detected: [runtime("codex")],
            owned: true,
            attached: true,
            ensureAttached: async () => {},
            refresh: () => {},
          }),
        ),
      ),
    );
    await click(dom, "Configure 1 selected");
    await chooseProject(dom, "Skip choosing a project");
    await click(dom, "Add and continue");
    await waitFor(() => byText(dom, "BUTTON", "Edit Agent setup"));
    assert.equal(byText(dom, "BUTTON", "Retry"), undefined);
    await click(dom, "Edit Agent setup");
    const label = byText(dom, "SPAN", "Agent name for Codex");
    const [name] = dom.findAll(
      dom.container,
      (el) =>
        el.tagName === "INPUT" &&
        el.getAttribute("aria-labelledby") === label.getAttribute("id"),
    );
    await act(() =>
      dom
        .reactProps(name)
        .onChange({ currentTarget: { value: "Edited agent" } }),
    );
    await click(dom, "Add and continue");
    await waitFor(() => issued.length === 2 && reads > 0);
    assert.notEqual(issued[0].intent_id, issued[1].intent_id);
    assert.equal(issued[1].agent.agent_id, issued[0].agent.agent_id);
    assert.equal(issued[1].agent.name, "Edited agent");
    assert.match(dom.container.textContent, /Waiting for Machine/);
    assert.doesNotMatch(
      dom.container.textContent,
      /Agent removed/,
      "missing before observation is not removal",
    );
    agents = [
      {
        ...active(issued[1].agent.agent_id, "codex"),
        credential_active: false,
      },
    ];
    const readBinding = () =>
      act(() =>
        queryClient.invalidateQueries({ queryKey: ["machine-binding"] }),
      );
    await readBinding();
    agents = [];
    await readBinding();
    await waitFor(() => /Agent removed/.test(dom.container.textContent));
    assert.equal(byText(dom, "BUTTON", "Retry"), undefined);
    const terminalReads = reads;
    await act(() => delay(1_900));
    assert.equal(reads, terminalReads);
  } finally {
    await act(() => root.unmount());
    queryClient.clear();
  }
});

test("a requested runtime preview replaces the older matching session options", async (t) => {
  const dom = createTestDom();
  let requested = false;
  const model = (name) => ({
    id: "model",
    category: "model",
    name: "Model",
    options: [{ name, value: name.toLowerCase().replace(" ", "-") }],
  });
  const { vite, root } = await lifecycleHarness(
    t,
    {
      HTMLElement: dom.HTMLElement,
      CSS: { supports: () => false },
      fetch: mockApi(async (url, request) => {
        assert.match(url, /runtime-options\/codex$/);
        if (request.method === "POST") {
          requested = true;
          return Response.json({ state: "pending" });
        }
        return Response.json({
          state: "ready",
          options: [model(requested ? "Fresh model" : "Cached model")],
        });
      }),
    },
    { dom },
  );
  const { AgentOptionEditor, defaultOptions } = await vite.ssrLoadModule(
    "/src/pages/fleet/AgentSetupFields.tsx",
  );
  const { queryClient, revalidateSession } = await vite.ssrLoadModule(
    "/src/api/session.ts",
  );
  await revalidateSession();
  try {
    await act(() =>
      root.render(
        h(
          QueryClientProvider,
          { client: queryClient },
          h(AgentOptionEditor, {
            path,
            harness: "codex",
            channel: "app-server",
            value: defaultOptions,
            observed: [model("Session model")],
            canRefresh: true,
            canEditExtras: true,
            onChange: () => {},
          }),
        ),
      ),
    );
    const optionControl = "Follow runtime default";
    await waitFor(() => byText(dom, "BUTTON", optionControl));
    await click(dom, optionControl);
    assert.match(dom.container.textContent, /Session model/);
    await click(dom, "Refresh available options");
    await waitFor(() => /Fresh model/.test(dom.container.textContent));
    assert.doesNotMatch(
      dom.container.textContent,
      /Session model|Cached model/,
    );
  } finally {
    await act(() => root.unmount());
    queryClient.clear();
  }
});

test("Directory discovery stays machine-scoped, then creates one root per folder, preserves failures, and requires opt-in mapping and default", async (t) => {
  const dom = createTestDom();
  const reads = [];
  const creates = [];
  const maps = [];
  const defaults = [];
  const used = [];
  const empty = () => ({ directories: [], mappings: [], projects: [] });
  const alpha = { name: "alpha", path: "/synthetic/private/alpha" };
  const beta = { name: "beta", path: "/synthetic/private/beta" };
  const taken = { name: "alpha", path: "/synthetic/alternate/alpha" };
  let inventory = empty();
  let definitions = [];
  let default_project_id = null;
  let rejectBeta = true;
  const { vite, root } = await lifecycleHarness(
    t,
    {
      fetch: mockApi(async (url, request) => {
        if (url.endsWith("/project-directories")) {
          reads.push(url);
          return Response.json(inventory);
        }
        if (url.endsWith("/default-project")) {
          defaults.push(await request.json());
          default_project_id = defaults.at(-1).default_project_id;
          return new Response(null, { status: 204 });
        }
        if (url.endsWith("/projects")) {
          if (request.method === "GET")
            return Response.json({ projects: definitions, default_project_id });
          const body = await request.json();
          creates.push(body);
          if (body.name === "beta" && rejectBeta)
            return new Response(null, { status: 503 });
          const id = body.name;
          const project = {
            name: id,
            project_id: id,
            roots: [{ root_id: id, match_name: id, logical_name: id }],
            primary_root_id: id,
          };
          definitions = [...definitions, project];
          inventory = {
            ...inventory,
            projects: [
              ...inventory.projects,
              {
                project_id: id,
                roots: [
                  {
                    root_id: id,
                    resolution: { status: "mapped", path: body.roots[0].path },
                  },
                ],
              },
            ],
          };
          return Response.json(project);
        }
        if (url.endsWith("/projects/alpha/machines/owned-machine")) {
          maps.push(await request.json());
          inventory.projects.find(
            ({ project_id }) => project_id === "alpha",
          ).roots[0].resolution.path = maps.at(-1).roots[0].path;
          return new Response(null, { status: 204 });
        }
        return Response.json([]);
      }),
    },
    { dom },
  );
  const { OnboardingProjectRow } = await vite.ssrLoadModule(
    "/src/components/OnboardingProjectRow.tsx",
  );
  const { queryClient } = await vite.ssrLoadModule("/src/api/session.ts");
  const render = (attached) =>
    act(() =>
      root.render(
        h(
          QueryClientProvider,
          { client: queryClient },
          h(OnboardingProjectRow, {
            scope,
            machine: path.machine,
            attached,
            canWrite: true,
            onUse: (choice) => used.push(choice.project_id),
          }),
        ),
      ),
    );
  const button = (name) => byText(dom, "BUTTON", name);
  const checkAll = () =>
    act(() => {
      for (const el of dom.findAll(
        dom.container,
        (el) =>
          el.tagName === "INPUT" && el.type === "checkbox" && !el.disabled,
      )) {
        assert.equal(
          dom.reactProps(el).checked,
          false,
          "folders start unchecked",
        );
        dom.reactProps(el).onChange({ currentTarget: { checked: true } });
      }
    });
  try {
    await render(false);
    assert.equal(reads.length, 0);
    await render(true);
    await waitFor(() => /No folders found yet/.test(dom.container.textContent));
    assert.equal(reads.length, 1);
    // Refresh re-reads the reported inventory. An empty state never creates anything.
    inventory = { ...empty(), directories: [alpha] };
    await click(dom, "Refresh folders");
    await waitFor(() => button("Add and use"));
    assert.deepEqual(creates, []);
    inventory = { ...empty(), directories: [alpha, taken] };
    await click(dom, "Refresh folders");
    await waitFor(() =>
      button("2 local folders found · Choose projects (optional)"),
    );
    await click(dom, "2 local folders found · Choose projects (optional)");
    await checkAll();
    assert.equal(button("Add 2 projects").disabled, true);
    assert.match(
      dom.container.textContent,
      /Choose only one folder per project name/,
    );
    assert.deepEqual(creates, []);
    inventory = { ...empty(), directories: [alpha, beta] };
    await click(dom, "Refresh folders");
    await waitFor(
      () =>
        !dom.container.textContent.includes(
          "Choose only one folder per project name",
        ),
    );
    const betaBox = dom.findAll(
      dom.container,
      (el) => el.tagName === "INPUT" && el.type === "checkbox",
    )[1];
    await act(() =>
      dom.reactProps(betaBox).onChange({ currentTarget: { checked: true } }),
    );
    await click(dom, "Add 2 projects");
    await waitFor(
      () =>
        /Could not save this folder/.test(dom.container.textContent) &&
        button("Set alpha as Workspace default"),
    );
    assert.deepEqual(
      creates,
      [alpha, beta].map(({ name, path: folder }) => ({
        name,
        machine_id: path.machine,
        roots: [{ path: folder, primary: true }],
      })),
    );
    assert.deepEqual(
      defaults,
      [],
      "creating a project does not set the default",
    );
    await click(dom, "Set alpha as Workspace default");
    await waitFor(() =>
      /Inherit Workspace · alpha/.test(dom.container.textContent),
    );
    assert.deepEqual(defaults, [{ default_project_id: "alpha" }]);
    rejectBeta = false;
    await click(dom, "Add 1 project");
    await waitFor(() => used.includes("beta"));
    assert.equal(creates.filter(({ name }) => name === "alpha").length, 1);
    inventory = { ...inventory, directories: [alpha, taken, beta] };
    await act(() =>
      queryClient.invalidateQueries({
        queryKey: [
          "workspace",
          scope.org,
          scope.workspace,
          "project",
          "machine",
          path.machine,
        ],
      }),
    );
    await waitFor(() => button("Map to existing project · alpha"));
    assert.deepEqual(maps, []);
    await click(dom, "Map to existing project · alpha");
    await waitFor(() => maps.length === 1);
    assert.deepEqual(maps, [
      { roots: [{ root_id: "alpha", path: taken.path }] },
    ]);
    await waitFor(() => {
      const row = dom.findAll(
        dom.container,
        (el) =>
          el.getAttribute("class") === "onboarding-directory" &&
          el.textContent.includes("private") &&
          el.textContent.includes("alpha"),
      )[0];
      return (
        row?.textContent.includes("Map to existing project · alpha") &&
        !row.textContent.includes("Use alpha")
      );
    });
    assert.doesNotMatch(dom.container.textContent, /\/synthetic\//);
    assert.ok(
      reads.every((url) =>
        url.endsWith(
          `/workspaces/${scope.workspace}/machines/${path.machine}/project-directories`,
        ),
      ),
    );
  } finally {
    await act(() => root.unmount());
    queryClient.clear();
  }
});

test("Changing the browser session stops an in-flight folder batch before its next write", async (t) => {
  const dom = createTestDom();
  const writes = [];
  let account = "first-account";
  const firstWrite = Promise.withResolvers();
  const { vite, root } = await lifecycleHarness(
    t,
    {
      fetch: async (request) => {
        const { pathname } = new URL(request.url);
        if (pathname.endsWith("/auth/session"))
          return Response.json({
            account_id: account,
            csrf_token: account,
            organizations: [],
          });
        if (pathname.endsWith("/project-directories"))
          return Response.json({
            directories: ["alpha", "beta"].map((name) => ({
              name,
              path: `/synthetic/private/${name}`,
            })),
            projects: [],
            mappings: [],
          });
        if (pathname.endsWith("/projects") && request.method === "POST") {
          const body = await request.json();
          writes.push([body.name, request.headers.get("x-owlspace-csrf")]);
          if (writes.length === 1) await firstWrite.promise;
          return new Response(null, { status: 503 });
        }
        return Response.json({ projects: [] });
      },
    },
    { dom },
  );
  const { clearIdentity, queryClient } = await vite.ssrLoadModule(
    "/src/api/session.ts",
  );
  const { OnboardingProjectRow } = await vite.ssrLoadModule(
    "/src/components/OnboardingProjectRow.tsx",
  );
  try {
    await act(() =>
      root.render(
        h(
          QueryClientProvider,
          { client: queryClient },
          h(OnboardingProjectRow, {
            scope,
            machine: path.machine,
            attached: true,
            canWrite: true,
            onUse: () => assert.fail("stale project write became usable"),
          }),
        ),
      ),
    );
    const discovery = "2 local folders found · Choose projects (optional)";
    await waitFor(() => byText(dom, "BUTTON", discovery));
    await click(dom, discovery);
    await act(() => {
      const boxes = dom.findAll(dom.container, (el) => el.type === "checkbox");
      for (const box of boxes)
        dom.reactProps(box).onChange({ currentTarget: { checked: true } });
    });
    await click(dom, "Add 2 projects");
    await waitFor(() => writes.length === 1);
    await act(async () => {
      account = "second-account";
      clearIdentity(false);
      firstWrite.resolve();
      await delay(30);
    });
    assert.deepEqual(writes, [["alpha", "first-account"]]);
  } finally {
    firstWrite.resolve();
    await act(() => root.unmount());
    queryClient.clear();
  }
});

test("Timeline offers folder discovery only in the first empty Agent DM and displays its inherited project", async (t) => {
  const dom = createTestDom();
  const matchMedia = () => ({
    matches: true,
    addEventListener() {},
    removeEventListener() {},
  });
  dom.window.matchMedia = matchMedia;
  const agent = active("agent-id");
  const channel = {
    id: "dm",
    kind: "dm",
    dm_agent_id: agent.agent_id,
    project_id: null,
    can_send: true,
    revision: 7,
    thread_epoch: 1,
    members: [],
    agent_activities: [],
  };
  const people = {
    roster: [],
    members: [],
    agents: [agent],
    fleet: [
      {
        machine: {
          machine_id: path.machine,
          kind: "local_daemon",
          owned_by_me: true,
          credential_active: true,
        },
        agents: [agent],
      },
    ],
  };
  const saves = [];
  let created = false;
  let failDirectoryRead = true;
  let holdHistory;
  const project = {
    project_id: "repository",
    name: "repository",
    roots: [{ root_id: "root", match_name: "repository" }],
    primary_root_id: "root",
  };
  const { vite, root } = await lifecycleHarness(
    t,
    {
      matchMedia,
      CSS: { supports: () => false },
      HTMLElement: dom.HTMLElement,
      fetch: mockApi(async (url, request) => {
        if (url.endsWith("/projects")) {
          if (request.method === "POST") {
            created = true;
            return Response.json(project);
          }
          return Response.json({
            projects: [
              { project_id: "studio", name: "Studio", roots: [] },
              ...(created ? [project] : []),
            ],
            default_project_id: "studio",
          });
        }
        if (url.endsWith("/project-directories")) {
          if (failDirectoryRead) return new Response(null, { status: 503 });
          return Response.json({
            directories: [
              { name: "repository", path: "/synthetic/private/repository" },
            ],
            projects: created
              ? [
                  {
                    project_id: "repository",
                    roots: [
                      {
                        root_id: "root",
                        resolution: {
                          status: "mapped",
                          path: "/synthetic/private/repository",
                        },
                      },
                    ],
                  },
                ]
              : [],
            mappings: [],
          });
        }
        if (url.endsWith("/channels/dm")) {
          if (request.method === "PATCH") {
            saves.push(await request.json());
            return new Response(null, { status: 409 });
          }
          return Response.json(channel);
        }
        if (url.endsWith("/channels/dm/messages") && holdHistory)
          await holdHistory.promise;
        return Response.json({
          messages: [],
          has_earlier: false,
          has_more: false,
        });
      }),
    },
    { dom },
  );
  const { queryClient } = await vite.ssrLoadModule("/src/api/session.ts");
  const { Timeline } = await vite.ssrLoadModule(
    "/src/pages/discussions/Timeline.tsx",
  );
  const { WorkspaceProjection } = await vite.ssrLoadModule(
    "/src/shell/WorkspaceProjection.ts",
  );
  const { WorkBarSlots } = await vite.ssrLoadModule("/src/shell/WorkBar.tsx");
  const actions = dom.document.createElement("div");
  dom.container.appendChild(actions);
  const render = (thread_epoch, projectFields = {}) =>
    act(() =>
      root.render(
        h(
          QueryClientProvider,
          { client: queryClient },
          h(
            MemoryRouter,
            null,
            h(
              WorkspaceProjection,
              { value: { people, channels: { data: [] }, interruptedAt: 0 } },
              h(
                WorkBarSlots.Provider,
                { value: { actions } },
                h(Timeline, {
                  path: { ...scope, channel: channel.id },
                  org: {
                    organization_id: scope.org,
                    role: "owner",
                    workspaces: [],
                  },
                  channel: { ...channel, thread_epoch, ...projectFields },
                  title: "Studio Agent",
                  people,
                  account: "me",
                  workspace: "Studio",
                  workspaceWrite: true,
                  workspaceAdmin: true,
                  readOnly: false,
                  unread: false,
                  cardLink: (id) => `/cards/${id}`,
                  onError: assert.ifError,
                }),
              ),
            ),
          ),
        ),
      ),
    );
  try {
    await render(1);
    await waitFor(() =>
      /Could not read reported folders/.test(dom.container.textContent),
    );
    assert.doesNotMatch(dom.container.textContent, /No folders found yet/);
    failDirectoryRead = false;
    await click(dom, "Retry");
    await waitFor(() => byText(dom, "BUTTON", "Add and use"));
    assert.match(dom.container.textContent, /repository/);
    assert.match(dom.container.textContent, /Inherit Workspace · Studio/);
    await click(dom, "Add and use");
    await waitFor(
      () =>
        !!dom.findAll(
          dom.container,
          (el) =>
            el.getAttribute("role") === "alert" &&
            el.textContent.includes("project"),
        ).length,
    );
    await waitFor(() => byText(dom, "BUTTON", "Use repository"));
    holdHistory = Promise.withResolvers();
    let refreshHistory;
    await act(async () => {
      refreshHistory = queryClient.invalidateQueries({
        queryKey: [
          "workspace",
          scope.org,
          scope.workspace,
          "channels",
          channel.id,
          "history",
        ],
      });
      await delay(20);
    });
    assert.equal(byText(dom, "BUTTON", "Use repository"), undefined);
    await act(async () => {
      holdHistory.resolve();
      await refreshHistory;
    });
    await waitFor(() => byText(dom, "BUTTON", "Use repository"));
    assert.match(dom.container.textContent, /Could not use/);
    const projectPill = () =>
      dom.findAll(
        actions,
        (el) =>
          el.tagName === "BUTTON" &&
          (el.getAttribute("class") ?? "").includes("thread-project-pill"),
      )[0];
    await render(1, {
      effective_project_id: project.project_id,
      project_source: "agent",
    });
    await waitFor(() => projectPill()?.textContent === project.name);
    assert.equal(byText(dom, "BUTTON", "Use repository"), undefined);
    await act(() => dom.reactProps(projectPill()).onClick());
    await waitFor(() =>
      byText(dom, "BUTTON", "Inherit Agent default · repository"),
    );
    await render(2, {
      effective_project_id: "studio",
      project_source: "workspace",
    });
    assert.equal(byText(dom, "BUTTON", "Add and use"), undefined);
    await waitFor(() => byText(dom, "BUTTON", "Inherit Workspace · Studio"));
    await render(2, {
      project_id: project.project_id,
      effective_project_id: project.project_id,
      project_source: "dm",
    });
    // The override stays selected. Its clear option cannot guess the hidden default.
    const projectControl = dom
      .findAll(dom.container, (el) => el.tagName === "DIALOG")
      .flatMap((dialog) =>
        dom.findAll(
          dialog,
          (el) => el.tagName === "BUTTON" && el.textContent === "repository",
        ),
      )[0];
    assert.ok(projectControl);
    await act(() => dom.reactProps(projectControl).onClick());
    await waitFor(() => /Inherit defaults/.test(dom.container.textContent));
    assert.doesNotMatch(
      dom.container.textContent,
      /Inherit Workspace · Studio/,
    );
    assert.deepEqual(saves, [
      {
        action: "set_project",
        expected_revision: 7,
        project_id: "repository",
      },
    ]);
  } finally {
    holdHistory?.resolve();
    await act(() => root.unmount());
    queryClient.clear();
  }
});

test("Project Picker summarizes null overrides without changing the stored selection", async (t) => {
  const dom = createTestDom();
  const projects = [
    { project_id: "workspace", name: "Studio", roots: [] },
    { project_id: "board", name: "Repository", roots: [] },
    { project_id: "explicit", name: "Explicit", roots: [] },
  ];
  const { vite, root } = await lifecycleHarness(
    t,
    {
      fetch: mockApi(() =>
        Response.json({ projects, default_project_id: "workspace" }),
      ),
    },
    { dom },
  );
  const { queryClient } = await vite.ssrLoadModule("/src/api/session.ts");
  const { ProjectPicker } = await vite.ssrLoadModule(
    "/src/components/ProjectPicker.tsx",
  );
  const render = (selection, boardProject) =>
    act(() =>
      root.render(
        h(
          QueryClientProvider,
          { client: queryClient },
          h(ProjectPicker, {
            scope,
            selection,
            boardProject,
            canSelect: true,
            canManageProjects: false,
            label: "Project",
          }),
        ),
      ),
    );
  try {
    await render(null);
    await waitFor(() =>
      /Inherit Workspace · Studio/.test(dom.container.textContent),
    );
    await render(null, "board");
    assert.match(dom.container.textContent, /Inherit Board · Repository/);
    await render("explicit", "board");
    assert.match(dom.container.textContent, /Explicit/);
    assert.doesNotMatch(
      dom.container.textContent,
      /Inherit Board · Repository/,
    );
    assert.equal(inheritedProject(null, null, null), null);
  } finally {
    await act(() => root.unmount());
    queryClient.clear();
  }
});
