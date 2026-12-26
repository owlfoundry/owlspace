import assert from "node:assert/strict";
import { setImmediate } from "node:timers/promises";
import { test } from "node:test";
import { URL } from "node:url";
import { act, createElement as h } from "react";
import { MemoryRouter } from "react-router";
import {
  createPollingActivityGate,
  INTERACTIVE_POLL_IDLE_MS,
} from "../src/api/polling-activity.ts";
import { startWorkspaceSocket } from "../src/api/workspace-socket.ts";
import { lifecycleHarness } from "./lifecycle-harness.mjs";
import { createTestDom } from "./test-dom.mjs";

const oid = "0194f320-0001-7000-8000-000000000000";
const wid = "0194f320-0002-7000-8000-000000000000";
const bid = "0194f320-0003-7000-8000-000000000000";
const cid1 = "0194f320-0004-7000-8000-000000000000";
const cid2 = "0194f320-0005-7000-8000-000000000000";
const mid1 = "0194f320-0006-7000-8000-000000000000";
const mid2 = "0194f320-0007-7000-8000-000000000000";
const aid = "0194f320-0008-7000-8000-000000000000";
const accountId = "0194f320-0099-7000-8000-000000000000";
const principalId = "0194f320-0098-7000-8000-000000000000";

const org = {
  organization_id: oid,
  name: "OwlFoundry",
  slug: "owlfoundry",
  kind: "team",
  role: "owner",
  suspended: false,
  workspaces: [
    {
      workspace_id: wid,
      name: "Studio",
      slug: "studio",
      lifecycle: "active",
      effective_role: "admin",
      default_access: "write",
      is_default: true,
    },
  ],
};
const workspace = org.workspaces[0];

const flush = async () => {
  for (let i = 0; i < 4; i += 1) {
    await act(async () => {
      await new Promise((resolve) => globalThis.setTimeout(resolve, 5));
    });
  }
};

const flushFake = async (timers) => {
  for (let i = 0; i < 6; i += 1) {
    await act(async () => {
      await setImmediate();
      timers.tick(0);
    });
  }
};

test("authenticated cold start consumes session.capabilities with 0 /capabilities requests while anonymous 401 still fetches /capabilities", async (t) => {
  const dom = createTestDom();
  dom.document.cookie = "owlspace_logged_in=1";
  let signedIn = true;
  const requestedPaths = [];
  const capabilitiesPayload = {
    tenancy_mode: "multi_organization",
    auth_local_password: true,
    auth_local_signup: false,
    auth_owlauth: false,
    space_files_enabled: true,
    hosted_pages_enabled: true,
    surfaces: [],
  };

  const { vite, root } = await lifecycleHarness(
    t,
    {
      HTMLElement: dom.HTMLElement,
      fetch: async (input) => {
        const req =
          input instanceof globalThis.Request
            ? input
            : new globalThis.Request(input);
        const { pathname } = new URL(req.url);
        requestedPaths.push(pathname);
        if (pathname === "/api/browser/auth/session") {
          if (!signedIn) return new globalThis.Response(null, { status: 401 });
          return globalThis.Response.json({
            account_id: accountId,
            display_name: "Maya Lin",
            email: "maya@owlfoundry.org",
            csrf_token: "csrf-1",
            must_change_password: false,
            organizations: [],
            capabilities: capabilitiesPayload,
          });
        }
        if (pathname === "/api/browser/capabilities") {
          return globalThis.Response.json(capabilitiesPayload);
        }
        return globalThis.Response.json({});
      },
    },
    { dom },
  );

  const { QueryClientProvider } = await import("@tanstack/react-query");
  const { queryClient, clearIdentity, useSession, useCapabilities } =
    await vite.ssrLoadModule("/src/api/session.ts");

  let observed;
  function Probe() {
    const session = useSession();
    const capabilities = useCapabilities(
      session.data === undefined ? undefined : session.data !== null,
    );
    observed = {
      session: session.data,
      capabilities: capabilities.data,
      pending: session.isPending || capabilities.isPending,
    };
    return null;
  }

  try {
    await act(async () => {
      root.render(h(QueryClientProvider, { client: queryClient }, h(Probe)));
    });
    await flush();
    assert.equal(observed.pending, false);
    assert.deepEqual(observed.capabilities, capabilitiesPayload);
    assert.deepEqual(requestedPaths, ["/api/browser/auth/session"]);

    // Switch to anonymous 401: must fall back to GET /api/browser/capabilities.
    requestedPaths.length = 0;
    signedIn = false;
    await act(async () => {
      clearIdentity(false);
    });
    await flush();
    assert.equal(observed.session, null);
    assert.deepEqual(observed.capabilities, capabilitiesPayload);
    assert.deepEqual(requestedPaths, [
      "/api/browser/auth/session",
      "/api/browser/capabilities",
    ]);
  } finally {
    await act(() => root.unmount());
    queryClient.clear();
  }
});

test("F5 refresh with owlspace_logged_in=1 renders non-sensitive AppShellSkeleton without storing identity or workspace text", async (t) => {
  const dom = createTestDom();
  dom.document.cookie = "owlspace_logged_in=1";
  const localWrites = [];
  const sessionDeferred = Promise.withResolvers();

  const { vite, root } = await lifecycleHarness(
    t,
    {
      HTMLElement: dom.HTMLElement,
      localStorage: {
        getItem: () => null,
        setItem: (k, v) => localWrites.push([k, v]),
      },
      sessionStorage: {
        getItem: () => null,
        setItem: (k, v) => localWrites.push([k, v]),
      },
      fetch: () => sessionDeferred.promise,
    },
    { dom },
  );

  const { QueryClientProvider } = await import("@tanstack/react-query");
  const { App } = await vite.ssrLoadModule("/src/App.tsx");
  const { queryClient } = await vite.ssrLoadModule("/src/api/session.ts");

  try {
    await act(async () => {
      root.render(
        h(
          QueryClientProvider,
          { client: queryClient },
          h(
            MemoryRouter,
            {
              initialEntries: [`/organization/${oid}/workspaces/${wid}/boards`],
            },
            h(App),
          ),
        ),
      );
    });

    const bootShell = dom.findAll(dom.container, (el) =>
      (el.getAttribute?.("class") ?? "").includes("shell--boot-skeleton"),
    );
    assert.equal(bootShell.length, 1);
    assert.equal(bootShell[0].getAttribute("data-boot-shell"), "board");
    assert.doesNotMatch(dom.container.textContent, /OwlFoundry|Studio|Maya/);
    assert.deepEqual(localWrites, []);
  } finally {
    await act(() => root.unmount());
    queryClient.clear();
    sessionDeferred.resolve(new globalThis.Response(null, { status: 401 }));
  }
});

test("BoardSurface and WorkspaceCards consume inline card.summary with zero per-card GET /cards/{id} requests", async (t) => {
  const dom = createTestDom();
  const requestedPaths = [];
  const board = {
    id: bid,
    name: "Engineering",
    revision: 1,
    instructions: "",
    project_id: null,
    assigned_agent_attention: "only_mention",
    loop_guard_warning_override: null,
    loop_guard_hard_stop_override: null,
  };
  const columns = [
    {
      id: "col-ready",
      board_id: bid,
      name: "Ready",
      category: "ready",
      position: 0,
      revision: 1,
    },
    {
      id: "col-active",
      board_id: bid,
      name: "In progress",
      category: "active",
      position: 1,
      revision: 1,
    },
  ];
  const cardsPayload = [
    {
      id: cid1,
      board_id: bid,
      column_id: "col-active",
      category: "active",
      card_number: 101,
      position: 0,
      priority: "high",
      title: "Batch card summaries",
      body: "",
      label_ids: [],
      milestone_id: null,
      parent_card_id: null,
      execution_agent_id: null,
      sub_cards_total: 0,
      sub_cards_done: 0,
      archived_at: null,
      revision: 3,
      updated_at: "2026-12-26T12:00:00Z",
      summary: {
        assignee_principal_ids: [principalId],
        comment_count: 4,
        dependency_blocked: false,
        has_open_gate: true,
      },
    },
    {
      id: cid2,
      board_id: bid,
      column_id: "col-ready",
      category: "ready",
      card_number: 102,
      position: 1,
      priority: "medium",
      title: "Eliminate per-card N+1",
      body: "",
      label_ids: [],
      milestone_id: null,
      parent_card_id: null,
      execution_agent_id: null,
      sub_cards_total: 0,
      sub_cards_done: 0,
      archived_at: null,
      revision: 1,
      updated_at: "2026-12-26T12:05:00Z",
      summary: {
        assignee_principal_ids: [],
        comment_count: 0,
        dependency_blocked: true,
        has_open_gate: false,
      },
    },
  ];

  const { vite, root } = await lifecycleHarness(
    t,
    {
      HTMLElement: dom.HTMLElement,
      fetch: async (input) => {
        const req =
          input instanceof globalThis.Request
            ? input
            : new globalThis.Request(input);
        const { pathname } = new URL(req.url);
        requestedPaths.push(pathname);
        if (pathname.endsWith(`/boards/${bid}`))
          return globalThis.Response.json(board);
        if (pathname.endsWith("/boards"))
          return globalThis.Response.json([board]);
        if (pathname.endsWith("/columns"))
          return globalThis.Response.json(columns);
        if (pathname.endsWith("/cards"))
          return globalThis.Response.json(cardsPayload);
        if (pathname.endsWith("/members"))
          return globalThis.Response.json({
            members: [
              {
                account_id: accountId,
                principal_id: principalId,
                display_name: "Maya Lin",
                role: "admin",
              },
            ],
            next_cursor: null,
          });
        if (pathname.endsWith("/saved-view-defaults"))
          return globalThis.Response.json({ definition: null });
        return globalThis.Response.json([]);
      },
    },
    { dom },
  );

  const { QueryClient, QueryClientProvider } =
    await import("@tanstack/react-query");
  const client = new QueryClient({
    defaultOptions: {
      queries: { gcTime: Infinity, retry: false, staleTime: 60_000 },
    },
  });
  const { LocaleProvider } = await vite.ssrLoadModule("/src/i18n/provider.tsx");
  const { WorkspaceProjection } = await vite.ssrLoadModule(
    "/src/shell/WorkspaceProjection.ts",
  );
  const { BoardSurface } = await vite.ssrLoadModule(
    "/src/pages/boards/BoardColumns.tsx",
  );
  const { WorkspaceCards } = await vite.ssrLoadModule(
    "/src/pages/boards/WorkspaceCardsList.tsx",
  );

  const scope = { org: oid, workspace: wid };
  const people = {
    members: [
      {
        account_id: accountId,
        principal_id: principalId,
        display_name: "Maya Lin",
      },
    ],
    roster: [],
    fleet: [],
    fleetPending: false,
    fleetError: null,
    agents: [],
    agentsReady: true,
  };
  const props = { org, workspace, tenancy: "multi_organization" };

  try {
    await act(async () => {
      root.render(
        h(
          QueryClientProvider,
          { client },
          h(
            LocaleProvider,
            { initial: "en" },
            h(
              MemoryRouter,
              {
                initialEntries: [
                  `/organization/${oid}/workspaces/${wid}/boards/${bid}`,
                ],
              },
              h(
                WorkspaceProjection,
                {
                  value: {
                    people,
                    interruptedAt: 0,
                    channels: { data: [], isPending: false, error: null },
                  },
                },
                h(BoardSurface, {
                  props,
                  scope,
                  boardId: bid,
                  card: undefined,
                  cardLoading: false,
                  context: undefined,
                  account: accountId,
                  writable: true,
                  canManage: true,
                  back: () => {},
                  open: () => {},
                }),
              ),
            ),
          ),
        ),
      );
    });
    await flush();

    assert.match(dom.container.textContent, /Batch card summaries/);
    assert.match(dom.container.textContent, /Maya Lin/);
    assert.match(dom.container.textContent, /Decision/);
    assert.match(dom.container.textContent, /Waiting/);
    assert.equal(
      requestedPaths.filter(
        (p) => p.includes(`/cards/${cid1}`) || p.includes(`/cards/${cid2}`),
      ).length,
      0,
      "BoardSurface must make 0 per-card detail requests when card.summary is present",
    );

    await act(async () => {
      root.render(
        h(
          QueryClientProvider,
          { client },
          h(
            LocaleProvider,
            { initial: "en" },
            h(
              MemoryRouter,
              {
                initialEntries: [
                  `/organization/${oid}/workspaces/${wid}/boards?scope=workspace`,
                ],
              },
              h(
                WorkspaceProjection,
                {
                  value: {
                    people,
                    interruptedAt: 0,
                    channels: { data: [], isPending: false, error: null },
                  },
                },
                h(WorkspaceCards, {
                  props,
                  scope,
                  account: accountId,
                  writable: true,
                  canManage: true,
                  open: () => {},
                }),
              ),
            ),
          ),
        ),
      );
    });
    await flush();

    assert.match(dom.container.textContent, /Batch card summaries/);
    assert.match(dom.container.textContent, /Eliminate per-card N\+1/);
    assert.equal(
      requestedPaths.filter(
        (p) => p.includes(`/cards/${cid1}`) || p.includes(`/cards/${cid2}`),
      ).length,
      0,
      "WorkspaceCards must make 0 per-card detail requests when card.summary is present",
    );
  } finally {
    await act(() => root.unmount());
    client.clear();
  }
});

test("usePeople consumes single-shot GET /workspaces/{workspace}/agents with zero per-machine N+1 requests", async (t) => {
  const dom = createTestDom();
  const requestedPaths = [];
  const { vite, root } = await lifecycleHarness(
    t,
    {
      HTMLElement: dom.HTMLElement,
      fetch: async (input) => {
        const req =
          input instanceof globalThis.Request
            ? input
            : new globalThis.Request(input);
        const { pathname } = new URL(req.url);
        requestedPaths.push(pathname);
        if (pathname.endsWith("/members")) {
          return globalThis.Response.json({
            members: [
              {
                account_id: accountId,
                principal_id: principalId,
                display_name: "Maya Lin",
                role: "admin",
              },
            ],
            next_cursor: null,
          });
        }
        if (pathname.endsWith(`/workspaces/${wid}/agents`)) {
          return globalThis.Response.json([
            {
              machine: {
                machine_id: mid1,
                name: "Studio MacBook",
                kind: "local_daemon",
                owned_by_me: true,
                credential_active: true,
              },
              agents: [
                {
                  agent_id: aid,
                  name: "Builder",
                  presence: "online",
                  credential_active: true,
                  attention_ready: true,
                  dispatch_eligible: true,
                  delivery_purposes: ["attention"],
                  owner_can_write: true,
                },
              ],
            },
            {
              machine: {
                machine_id: mid2,
                name: "Empty Runner",
                kind: "local_daemon",
                owned_by_me: true,
                credential_active: true,
              },
              agents: [],
            },
          ]);
        }
        throw new Error(`Unexpected request ${pathname}`);
      },
    },
    { dom },
  );

  const { QueryClient, QueryClientProvider } =
    await import("@tanstack/react-query");
  const client = new QueryClient({
    defaultOptions: { queries: { gcTime: Infinity, retry: false } },
  });
  const { usePeople } = await vite.ssrLoadModule("/src/api/boards.ts");
  const scope = { org: oid, workspace: wid };

  let snapshot;
  function Probe() {
    snapshot = usePeople(scope);
    return null;
  }

  try {
    await act(async () => {
      root.render(h(QueryClientProvider, { client }, h(Probe)));
    });
    await flush();
    assert.equal(snapshot.agentsReady, true);
    assert.equal(snapshot.fleet.length, 2);
    assert.equal(snapshot.agents.length, 1);
    assert.equal(snapshot.agents[0].machine_id, mid1);
    assert.deepEqual(requestedPaths.sort(), [
      `/api/browser/organizations/${oid}/workspaces/${wid}/agents`,
      `/api/browser/organizations/${oid}/workspaces/${wid}/members`,
    ]);
  } finally {
    await act(() => root.unmount());
    client.clear();
  }
});

test("45s runtime account polling runs while foreground and active, silences after 2m idle or blur/hide, and resumes on fresh interaction", () => {
  const { Event, EventTarget } = globalThis;
  let clock = 1_000;
  let focused = true;
  let seq = 0;
  const timers = new Map();
  const doc = Object.assign(new EventTarget(), {
    visibilityState: "visible",
    hasFocus: () => focused,
  });
  const host = Object.assign(new EventTarget(), {
    document: doc,
    setTimeout(callback, delay) {
      const id = ++seq;
      timers.set(id, { callback, time: clock + delay });
      return id;
    },
    clearTimeout(id) {
      timers.delete(id);
    },
  });
  const advance = (ms) => {
    const end = clock + ms;
    while (true) {
      let earliestId;
      let earliest;
      for (const [id, entry] of timers) {
        if (entry.time <= end && (!earliest || entry.time < earliest.time)) {
          earliestId = id;
          earliest = entry;
        }
      }
      if (!earliest) break;
      clock = earliest.time;
      timers.delete(earliestId);
      earliest.callback();
    }
    clock = end;
  };
  function emit(target, name, trusted = true) {
    const event = new Event(name);
    Object.defineProperty(event, "isTrusted", { value: trusted });
    target.dispatchEvent(event);
  }

  const gate = createPollingActivityGate(host, () => clock);
  const transitions = [];
  const unsubscribe = gate.subscribe(() =>
    transitions.push([clock, gate.isActive()]),
  );

  assert.equal(gate.isActive(), true);
  assert.equal(timers.size, 1);

  // At 90s (< 120s idle budget), still active for 45s polls.
  advance(90_000);
  assert.equal(gate.isActive(), true);

  // At 120s (INTERACTIVE_POLL_IDLE_MS), gate flips false and leaves 0 recurring timers!
  advance(30_000);
  assert.equal(clock, 1_000 + INTERACTIVE_POLL_IDLE_MS);
  assert.equal(gate.isActive(), false);
  assert.equal(
    timers.size,
    0,
    "idle gate must leave 0 background timers while idle",
  );

  // Advancing 10 more minutes while untouched triggers 0 transitions and 0 timers.
  const countAtIdle = transitions.length;
  advance(600_000);
  assert.equal(gate.isActive(), false);
  assert.equal(transitions.length, countAtIdle);
  assert.equal(timers.size, 0);

  // Untrusted synthetic events must NOT wake the idle gate.
  emit(doc, "pointerdown", false);
  assert.equal(gate.isActive(), false);
  assert.equal(timers.size, 0);

  // Fresh trusted pointer interaction while visible & focused resumes active polling.
  emit(doc, "pointerdown");
  assert.equal(gate.isActive(), true);
  assert.equal(timers.size, 1);

  // Losing window focus immediately silences polling and clears the cutoff timer.
  focused = false;
  emit(host, "blur");
  assert.equal(gate.isActive(), false);
  assert.equal(timers.size, 0);

  // Regaining focus while hidden still stays silent.
  doc.visibilityState = "hidden";
  focused = true;
  emit(host, "focus");
  assert.equal(gate.isActive(), false);

  // Becoming visible + focused resumes polling.
  doc.visibilityState = "visible";
  emit(host, "focus");
  assert.equal(gate.isActive(), true);

  unsubscribe();
  gate.dispose();
  assert.equal(timers.size, 0);
});

test("AgentRuntimeAccounts stops 45s HTTP polling after 2 minutes of inactivity and on window blur", async (t) => {
  const dom = createTestDom();
  let focused = true;
  dom.document.visibilityState = "visible";
  dom.document.hasFocus = () => focused;
  let usageHits = 0;
  let accountsHits = 0;

  t.mock.timers.enable({ apis: ["setTimeout", "setInterval", "Date"] });

  const { vite, root } = await lifecycleHarness(
    t,
    {
      HTMLElement: dom.HTMLElement,
      fetch: async (input) => {
        const req =
          input instanceof globalThis.Request
            ? input
            : new globalThis.Request(input);
        const { pathname } = new URL(req.url);
        if (pathname.endsWith("/runtime-usage")) {
          usageHits += 1;
          return globalThis.Response.json({
            account: null,
            policy: null,
          });
        }
        if (pathname.endsWith("/runtime-accounts")) {
          accountsHits += 1;
          return globalThis.Response.json({
            reporting: "enabled",
            registered_slots: [],
            accounts: [],
          });
        }
        return globalThis.Response.json({});
      },
    },
    { dom },
  );

  const { QueryClient, QueryClientProvider } =
    await import("@tanstack/react-query");
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  const { LocaleProvider } = await vite.ssrLoadModule("/src/i18n/provider.tsx");
  const { AgentRuntimeAccounts } = await vite.ssrLoadModule(
    "/src/pages/fleet/AgentRuntimeAccounts.tsx",
  );

  try {
    await act(async () => {
      root.render(
        h(
          QueryClientProvider,
          { client },
          h(
            LocaleProvider,
            { initial: "en" },
            h(AgentRuntimeAccounts, {
              path: { org: oid, workspace: wid, machine: mid1, agent: aid },
              account: accountId,
              owner: true,
              edit: true,
              harness: "codex",
              offline: false,
            }),
          ),
        ),
      );
    });
    await flushFake(t.mock.timers);

    // Initial mount fetches once and schedules the 45s poll.
    assert.equal(usageHits, 1);
    assert.equal(accountsHits, 1);

    // At 45s and 90s (< 120s idle), 45s polling fires normally.
    await act(async () => {
      t.mock.timers.tick(45_000);
    });
    await flushFake(t.mock.timers);
    assert.equal(usageHits, 2);
    assert.equal(accountsHits, 2);

    await act(async () => {
      t.mock.timers.tick(45_000);
    });
    await flushFake(t.mock.timers);
    assert.equal(usageHits, 3);
    assert.equal(accountsHits, 3);

    // At 120s, idle cutoff fires BEFORE the 135s poll! Advancing across 135s..300s must make 0 HTTP requests!
    await act(async () => {
      t.mock.timers.tick(30_000); // t = 120s
    });
    await flushFake(t.mock.timers);
    await act(async () => {
      t.mock.timers.tick(180_000); // t = 300s (past 135s, 180s, 225s, 270s)
    });
    await flushFake(t.mock.timers);
    assert.equal(
      usageHits,
      3,
      "0 runtime-usage HTTP polls while idle > 2 minutes",
    );
    assert.equal(
      accountsHits,
      3,
      "0 runtime-accounts HTTP polls while idle > 2 minutes",
    );

    // User interacts (keydown) -> immediately resumes and refreshes stale >45s data.
    await act(async () => {
      dom.document.dispatchEvent({ type: "keydown", bubbles: true });
    });
    await flushFake(t.mock.timers);
    assert.equal(usageHits, 4);
    assert.equal(accountsHits, 4);

    // Window loses focus -> 0 polls across the next 90s!
    focused = false;
    await act(async () => {
      dom.window.dispatchEvent({ type: "blur", bubbles: false });
    });
    await flushFake(t.mock.timers);
    await act(async () => {
      t.mock.timers.tick(90_000);
    });
    await flushFake(t.mock.timers);
    assert.equal(usageHits, 4, "0 runtime-usage HTTP polls while unfocused");
    assert.equal(
      accountsHits,
      4,
      "0 runtime-accounts HTTP polls while unfocused",
    );
  } finally {
    await act(() => root.unmount());
    client.clear();
  }
});

test("workspace socket skips window.focus and brief grace HTTP bursts while WebSocket stays OPEN, and recovers after quiesce or disconnect", async (t) => {
  const { Event, EventTarget } = globalThis;
  let clock = 0;
  t.mock.method(Date, "now", () => clock);
  let seq = 0;
  const timers = new Map();
  const host = Object.assign(new EventTarget(), {
    document: Object.assign(new EventTarget(), { visibilityState: "visible" }),
    navigator: { onLine: true },
    location: new URL("https://owlspace.test/app/boards"),
    matchMedia: () => Object.assign(new EventTarget(), { matches: false }),
    setTimeout(callback, delay) {
      const id = ++seq;
      timers.set(id, { callback, time: clock + delay });
      return id;
    },
    clearTimeout: (id) => timers.delete(id),
  });
  const advance = (ms) => {
    clock += ms;
    for (const [id, timer] of timers) {
      if (timer.time <= clock) {
        timers.delete(id);
        timer.callback();
      }
    }
  };
  const show = (visible) => {
    host.document.visibilityState = visible ? "visible" : "hidden";
    host.document.dispatchEvent(new Event("visibilitychange"));
  };

  const sockets = [];
  let revalidations = 0;
  let domainRefreshes = 0;
  const stop = startWorkspaceSocket(
    wid,
    {
      revalidate: async () => {
        revalidations += 1;
        return true;
      },
      status: () => {},
      refresh: async () => {},
      observe: () => ({
        files: async () => {},
        domains: async () => {
          domainRefreshes += 1;
        },
        channels: async () => {},
      }),
    },
    host,
    (url) => {
      const socket = {
        url,
        readyState: 0,
        close() {
          this.readyState = 3;
          this.onclose?.();
        },
      };
      sockets.push(socket);
      return socket;
    },
  );

  // Initial connect & open performs 1 initial recovery.
  const flushTicks = async () => {
    for (let i = 0; i < 8; i += 1) await Promise.resolve();
  };
  sockets[0].readyState = 1;
  sockets[0].onopen();
  await flushTicks();
  assert.equal(revalidations, 1);
  assert.equal(domainRefreshes, 1);

  // Repeated window.focus events while WebSocket stays OPEN and active must trigger 0 HTTP requests.
  advance(5_000);
  host.dispatchEvent(new Event("focus"));
  await flushTicks();
  advance(5_000);
  host.dispatchEvent(new Event("focus"));
  await flushTicks();
  assert.equal(
    revalidations,
    1,
    "window.focus must not revalidate over HTTP while WS is OPEN",
  );
  assert.equal(domainRefreshes, 1);

  // Brief (< 15s) tab switch (active -> grace -> active) while WS stays OPEN must also trigger 0 HTTP bursts.
  show(false);
  advance(4_000);
  show(true);
  host.dispatchEvent(new Event("focus"));
  await flushTicks();
  assert.equal(sockets.length, 1);
  assert.equal(revalidations, 1);
  assert.equal(domainRefreshes, 1);

  // Quiescing (>= 15s hidden) parks WS, and returning reconnects + triggers 1 catch-up HTTP recovery.
  show(false);
  advance(15_000);
  show(true);
  assert.equal(sockets.length, 2);
  sockets[1].readyState = 1;
  sockets[1].onopen();
  await flushTicks();
  assert.equal(revalidations, 2);
  assert.equal(domainRefreshes, 2);

  // Disconnect while active schedules backoff; window.focus reconnects immediately and recovers on open.
  advance(1_000);
  sockets[1].readyState = 3;
  sockets[1].onclose();
  await flushTicks();
  assert.equal(revalidations, 3);
  host.dispatchEvent(new Event("focus"));
  assert.equal(
    sockets.length,
    3,
    "window.focus during disconnect backoff reconnects immediately",
  );
  sockets[2].readyState = 1;
  sockets[2].onopen();
  await flushTicks();
  assert.equal(revalidations, 4);
  assert.equal(domainRefreshes, 4);

  stop();
});
