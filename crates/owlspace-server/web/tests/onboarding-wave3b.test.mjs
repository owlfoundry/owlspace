import assert from "node:assert/strict";
import { test } from "node:test";
import { URL } from "node:url";
import { setTimeout as delay } from "node:timers/promises";
import { QueryClientProvider } from "@tanstack/react-query";
import { act, createElement as h } from "react";
import { lifecycleHarness } from "./lifecycle-harness.mjs";
import { createTestDom } from "./test-dom.mjs";
import {
  autoConnectStage,
  canAutoConnect,
} from "../src/pages/fleet/auto-connect.ts";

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
  const dm = { id: "dm", revision: 4 };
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
        if (url.endsWith("/agent-folders"))
          return Response.json({
            inventory: {
              directories: [{ name: "Studio", path: "/private/studio" }],
              suggestions: [],
            },
            agents: [],
            multi_folder_lanes: [],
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
    assert.ok(!byText(dom, "BUTTON", "Add and continue").disabled);
    await act(() =>
      dom.reactProps(grants[2]).onChange({ currentTarget: { checked: false } }),
    );
    await waitFor(() => dom.container.textContent.includes("Studio"));
    await click(dom, "Add and continue");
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
    assert.deepEqual(claude.folders, []);
    assert.deepEqual(codexSetup.agent.permissions, [
      "read",
      "write",
      "automation_write",
      "dispatch",
    ]);
    assert.deepEqual(codexSetup.folders, []);
    await act(() => slowClaude.resolve());
    await click(dom, "Retry");
    await act(() =>
      queryClient.invalidateQueries({
        predicate: ({ queryKey: [key] }) => key.domain === "machine-binding",
      }),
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
      queryClient.invalidateQueries({
        predicate: ({ queryKey: [key] }) => key.domain === "machine-binding",
      }),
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
      queryClient.invalidateQueries({
        predicate: ({ queryKey: [key] }) => key.domain === "machine-binding",
      }),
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
      "initial Agent folder settings do not mutate the DM",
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
        return Response.json({
          inventory: { directories: [], suggestions: [] },
          agents: [],
          multi_folder_lanes: [],
        });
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
    const { folders, ...original } = issued[0];
    assert.deepEqual(folders, []);
    assert.deepEqual(issued[1], {
      ...original,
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
        return Response.json({
          inventory: { directories: [], suggestions: [] },
          agents: [],
          multi_folder_lanes: [],
        });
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
        queryClient.invalidateQueries({
          predicate: ({ queryKey: [key] }) => key.domain === "machine-binding",
        }),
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
