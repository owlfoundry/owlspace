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
import {
  FOCUS_REVALIDATE_MIN_AGE_MS,
  startWorkspaceSocket,
} from "../src/api/workspace-socket.ts";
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
  let failNextRevalidate = false;
  const stop = startWorkspaceSocket(
    wid,
    {
      revalidate: async () => {
        revalidations += 1;
        if (failNextRevalidate) {
          failNextRevalidate = false;
          throw new Error("transient network error");
        }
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

  // Short (< 60s) window.focus events while WebSocket stays OPEN and active must trigger 0 HTTP requests.
  advance(5_000);
  host.dispatchEvent(new Event("focus"));
  await flushTicks();
  advance(13_000);
  host.dispatchEvent(new Event("focus"));
  await flushTicks();
  assert.equal(
    revalidations,
    1,
    "short window.focus (< 60s) must not revalidate over HTTP while WS is OPEN",
  );
  assert.equal(domainRefreshes, 1);

  // Brief (< 15s) tab switch (active -> grace -> active) within the 60s fresh window triggers 0 HTTP bursts.
  show(false);
  advance(88);
  show(true);
  host.dispatchEvent(new Event("focus"));
  await flushTicks();
  assert.equal(sockets.length, 1);
  assert.equal(revalidations, 1);
  assert.equal(domainRefreshes, 1);

  // Stale (>= 60s unsynced) window.focus while WS stays OPEN performs 1 coalesced recovery.
  advance(FOCUS_REVALIDATE_MIN_AGE_MS);
  host.dispatchEvent(new Event("focus"));
  await flushTicks();
  assert.equal(
    revalidations,
    2,
    "stale (>= 60s) window.focus performs 1 bounded recovery even while WS stays OPEN",
  );
  assert.equal(domainRefreshes, 2);

  // If a recovery fails (e.g. workspace hint during transient blip), the next focus retries immediately even < 60s.
  failNextRevalidate = true;
  sockets[0].onmessage({ data: '{"scope":"workspace"}' });
  await flushTicks();
  assert.equal(revalidations, 3);
  assert.equal(domainRefreshes, 2);
  advance(2_000);
  host.dispatchEvent(new Event("focus"));
  await flushTicks();
  assert.equal(
    revalidations,
    4,
    "failed prior recovery retries immediately on next window.focus",
  );
  assert.equal(domainRefreshes, 3);

  // Quiescing (>= 15s hidden) parks WS, and returning reconnects + triggers 1 catch-up HTTP recovery.
  show(false);
  advance(15_000);
  show(true);
  assert.equal(sockets.length, 2);
  sockets[1].readyState = 1;
  sockets[1].onopen();
  await flushTicks();
  assert.equal(revalidations, 5);
  assert.equal(domainRefreshes, 4);

  // Disconnect while active schedules backoff; window.focus reconnects immediately and recovers on open.
  advance(1_000);
  sockets[1].readyState = 3;
  sockets[1].onclose();
  await flushTicks();
  assert.equal(revalidations, 6);
  host.dispatchEvent(new Event("focus"));
  assert.equal(
    sockets.length,
    3,
    "window.focus during disconnect backoff reconnects immediately",
  );
  sockets[2].readyState = 1;
  sockets[2].onopen();
  await flushTicks();
  assert.equal(revalidations, 7);
  assert.equal(domainRefreshes, 6);

  stop();
});

test("real QueryClient + useWorkspaceSocket emits 0 HTTP requests on an 88ms tab switch after 18s staleTime", async (t) => {
  let clock = 1_000_000;
  t.mock.method(Date, "now", () => clock);
  const dom = createTestDom();
  dom.document.cookie = "";
  Object.assign(dom.window, {
    navigator: { onLine: true },
    location: new URL("https://owlspace.test/app/boards"),
    matchMedia: () => ({
      matches: false,
      addEventListener() {},
      removeEventListener() {},
    }),
  });

  const sockets = [];
  class MockWebSocket {
    constructor(url) {
      this.url = url;
      this.readyState = 0;
      sockets.push(this);
    }
    close() {
      this.readyState = 3;
      this.onclose?.();
    }
  }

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
      WebSocket: MockWebSocket,
      navigator: dom.window.navigator,
      location: dom.window.location,
      fetch: async (input) => {
        const req =
          input instanceof globalThis.Request
            ? input
            : new globalThis.Request(input);
        const { pathname } = new URL(req.url);
        requestedPaths.push(pathname);
        if (pathname === "/api/browser/auth/session") {
          return globalThis.Response.json({
            account_id: accountId,
            display_name: "Maya Lin",
            email: "maya@owlfoundry.org",
            csrf_token: "csrf-short-focus",
            must_change_password: false,
            organizations: [org],
            capabilities: capabilitiesPayload,
          });
        }
        if (pathname.endsWith("/boards")) {
          return globalThis.Response.json([
            {
              id: bid,
              workspace_id: wid,
              name: "Delivery",
              position: 0,
              auto_archive_days: null,
              revision: 1,
            },
          ]);
        }
        if (pathname.endsWith("/agents")) {
          return globalThis.Response.json([]);
        }
        if (pathname.endsWith("/cards")) {
          return globalThis.Response.json([]);
        }
        return globalThis.Response.json({});
      },
    },
    { dom },
  );

  const { QueryClientProvider, useQuery } =
    await import("@tanstack/react-query");
  const { queryClient, clearIdentity, useSession } = await vite.ssrLoadModule(
    "/src/api/session.ts",
  );
  const { boardsOptions, cardsOptions } =
    await vite.ssrLoadModule("/src/api/boards.ts");
  const { workspaceAgentsOptions } =
    await vite.ssrLoadModule("/src/api/fleet.ts");
  const { useWorkspaceSocket } = await vite.ssrLoadModule("/src/api/ws.ts");

  const scope = { org: oid, workspace: wid };
  function WorkspaceProbe() {
    useSession();
    useWorkspaceSocket(oid, wid);
    useQuery(boardsOptions(scope));
    useQuery(cardsOptions(scope, true));
    useQuery(workspaceAgentsOptions(scope));
    return null;
  }

  try {
    clearIdentity(false);
    await act(async () => {
      root.render(
        h(QueryClientProvider, { client: queryClient }, h(WorkspaceProbe)),
      );
    });
    await flush();
    assert.equal(sockets.length, 1);
    await act(async () => {
      sockets[0].readyState = 1;
      sockets[0].onopen();
    });
    await flush();

    // Clear initial mount + WS onopen requests, then advance 18s (> 15s default staleTime and session staleTime=0).
    requestedPaths.length = 0;
    clock += 18_000;

    // Brief 88ms tab switch (visible -> hidden -> visible) + window.focus while WS remains continuously OPEN.
    await act(async () => {
      dom.document.visibilityState = "hidden";
      dom.document.dispatchEvent({ type: "visibilitychange", bubbles: true });
      dom.window.dispatchEvent({ type: "visibilitychange", bubbles: false });
    });
    clock += 88;
    await act(async () => {
      dom.document.visibilityState = "visible";
      dom.document.dispatchEvent({ type: "visibilitychange", bubbles: true });
      dom.window.dispatchEvent({ type: "visibilitychange", bubbles: false });
      dom.window.dispatchEvent({ type: "focus", bubbles: false });
    });
    await flush();

    assert.deepEqual(
      requestedPaths,
      [],
      "short (< 60s) 88ms tab switch after 18s staleTime must emit 0 HTTP requests while WS is OPEN",
    );
  } finally {
    await act(() => root.unmount());
    clearIdentity(false);
  }
});

test("real QueryClient + useWorkspaceSocket revalidates on stale (>= 60s) window.focus and catches an expired 401 session even while WS stays OPEN", async (t) => {
  let clock = 2_000_000;
  t.mock.method(Date, "now", () => clock);
  const dom = createTestDom();
  dom.document.cookie = "";
  Object.assign(dom.window, {
    navigator: { onLine: true },
    location: new URL("https://owlspace.test/app/boards"),
    matchMedia: () => ({
      matches: false,
      addEventListener() {},
      removeEventListener() {},
    }),
  });

  const sockets = [];
  class MockWebSocket {
    constructor(url) {
      this.url = url;
      this.readyState = 0;
      sockets.push(this);
    }
    close() {
      this.readyState = 3;
      this.onclose?.();
    }
  }

  let sessionValid = true;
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
      WebSocket: MockWebSocket,
      navigator: dom.window.navigator,
      location: dom.window.location,
      fetch: async (input) => {
        const req =
          input instanceof globalThis.Request
            ? input
            : new globalThis.Request(input);
        const { pathname } = new URL(req.url);
        requestedPaths.push(pathname);
        if (pathname === "/api/browser/auth/session") {
          if (!sessionValid) {
            return new globalThis.Response(null, { status: 401 });
          }
          return globalThis.Response.json({
            account_id: accountId,
            display_name: "Maya Lin",
            email: "maya@owlfoundry.org",
            csrf_token: "csrf-stale-focus",
            must_change_password: false,
            organizations: [org],
            capabilities: capabilitiesPayload,
          });
        }
        return globalThis.Response.json([]);
      },
    },
    { dom },
  );

  const { QueryClientProvider } = await import("@tanstack/react-query");
  const { queryClient, clearIdentity, useSession } = await vite.ssrLoadModule(
    "/src/api/session.ts",
  );
  const { useWorkspaceSocket } = await vite.ssrLoadModule("/src/api/ws.ts");

  let observedSession;
  function SessionSocketProbe() {
    const session = useSession();
    observedSession = session.data;
    useWorkspaceSocket(
      session.data ? oid : undefined,
      session.data ? wid : undefined,
    );
    return null;
  }

  try {
    clearIdentity(false);
    await act(async () => {
      root.render(
        h(QueryClientProvider, { client: queryClient }, h(SessionSocketProbe)),
      );
    });
    await flush();
    assert.equal(sockets.length, 1);
    await act(async () => {
      sockets[0].readyState = 1;
      sockets[0].onopen();
    });
    await flush();
    assert.equal(observedSession?.account_id, accountId);

    // Server session expires while the tab stays visible and WebSocket remains OPEN with no hint.
    sessionValid = false;
    requestedPaths.length = 0;
    clock += FOCUS_REVALIDATE_MIN_AGE_MS;

    await act(async () => {
      dom.window.dispatchEvent({ type: "focus", bubbles: false });
    });
    await flush();

    assert.ok(
      requestedPaths.includes("/api/browser/auth/session"),
      "stale (>= 60s) window.focus triggers session revalidation",
    );
    assert.equal(
      observedSession,
      null,
      "expired 401 session clears identity immediately on stale window.focus",
    );
    assert.equal(
      sockets[0].readyState,
      3,
      "expired session parks the open workspace socket",
    );
  } finally {
    await act(() => root.unmount());
    clearIdentity(false);
  }
});

test("BoardSurface preserves server summary.dependency_blocked across same-revision CardInspector detail with an archived done predecessor", async (t) => {
  const dom = createTestDom();
  const archivedPredId = "0194f320-0011-7000-8000-000000000000";
  const doneDownstreamId = "0194f320-0012-7000-8000-000000000000";
  const board = {
    id: bid,
    workspace_id: wid,
    name: "Release",
    position: 0,
    auto_archive_days: null,
    revision: 1,
  };
  const columns = [
    {
      id: "col-done",
      board_id: bid,
      name: "Done",
      category: "done",
      position: 0,
      revision: 1,
    },
  ];
  const archivedPredecessor = {
    id: archivedPredId,
    board_id: bid,
    column_id: "col-done",
    category: "done",
    card_number: 201,
    position: 0,
    priority: "medium",
    title: "Archived done prerequisite",
    body: "",
    label_ids: [],
    milestone_id: null,
    parent_card_id: null,
    execution_agent_id: null,
    sub_cards_total: 0,
    sub_cards_done: 0,
    archived_at: "2026-12-20T00:00:00Z",
    revision: 4,
    updated_at: "2026-12-20T00:00:00Z",
    summary: {
      assignee_principal_ids: [],
      comment_count: 0,
      dependency_blocked: false,
      has_open_gate: false,
    },
  };
  const doneDownstream = {
    id: doneDownstreamId,
    board_id: bid,
    column_id: "col-done",
    category: "done",
    card_number: 202,
    position: 1,
    priority: "high",
    title: "Downstream card with archived predecessor",
    body: "",
    label_ids: [],
    milestone_id: null,
    parent_card_id: null,
    execution_agent_id: null,
    sub_cards_total: 0,
    sub_cards_done: 0,
    archived_at: null,
    revision: 5,
    updated_at: "2026-12-26T12:00:00Z",
    summary: {
      assignee_principal_ids: [],
      comment_count: 0,
      dependency_blocked: true,
      has_open_gate: false,
    },
  };
  const sameRevisionDetail = {
    ...doneDownstream,
    assignee_principal_ids: [],
    prerequisite_ids: [archivedPredId],
    blocking_gate: null,
    work_claim: null,
    artifacts: [],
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
        const u = new URL(req.url);
        const { pathname, searchParams } = u;
        if (pathname.endsWith(`/boards/${bid}`))
          return globalThis.Response.json(board);
        if (pathname.endsWith("/columns"))
          return globalThis.Response.json(columns);
        if (pathname.endsWith(`/cards/${doneDownstreamId}`))
          return globalThis.Response.json(sameRevisionDetail);
        if (pathname.endsWith("/cards")) {
          return globalThis.Response.json(
            searchParams.get("include_archived") === "true"
              ? [archivedPredecessor, doneDownstream]
              : [doneDownstream],
          );
        }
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
      queries: {
        gcTime: Infinity,
        retry: false,
        staleTime: 60_000,
        refetchOnWindowFocus: false,
      },
    },
  });
  const { LocaleProvider } = await vite.ssrLoadModule("/src/i18n/provider.tsx");
  const { WorkspaceProjection } = await vite.ssrLoadModule(
    "/src/shell/WorkspaceProjection.ts",
  );
  const { cardOptions } = await vite.ssrLoadModule("/src/api/boards.ts");
  const { BoardSurface } = await vite.ssrLoadModule(
    "/src/pages/boards/BoardColumns.tsx",
  );

  const scope = { org: oid, workspace: wid };
  const people = { members: [], agents: [], principals: new Map() };
  const props = { org, workspace, tenancy: "multi_organization" };

  try {
    // Cache the same-revision detail snapshot (as CardInspector does when opened and closed).
    await client.fetchQuery(cardOptions(scope, doneDownstreamId));
    await act(async () => {
      root.render(
        h(
          QueryClientProvider,
          { client },
          h(
            LocaleProvider,
            null,
            h(
              WorkspaceProjection.Provider,
              {
                value: {
                  people,
                  channels: { data: [], isPending: false },
                  interruptedAt: 0,
                },
              },
              h(
                MemoryRouter,
                { initialEntries: [`/${oid}/${wid}/boards/${bid}`] },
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

    assert.match(
      dom.container.textContent,
      /Waiting on another card/,
      "same-revision detail must not clear server summary.dependency_blocked when prerequisite is archived",
    );

    // Even if a strictly newer detail snapshot arrives before list refresh, local derivation must reject archived prerequisites.
    client.setQueryData(cardOptions(scope, doneDownstreamId).queryKey, {
      ...sameRevisionDetail,
      revision: 6,
    });
    await flush();
    assert.match(
      dom.container.textContent,
      /Waiting on another card/,
      "newer-revision local fallback must also treat archived done prerequisites as unsatisfied",
    );
  } finally {
    await act(() => root.unmount());
    client.clear();
  }
});

test("cold-start locale chunk load failure renders static CSP-safe recovery UI with manual Reload", async (t) => {
  const dom = createTestDom();
  const { vite, root } = await lifecycleHarness(
    t,
    { HTMLElement: dom.HTMLElement },
    { dom },
  );
  const { resolveBootstrapElement } = await vite.ssrLoadModule(
    "/src/components/AppRecovery.tsx",
  );

  let reloads = 0;
  try {
    const element = await resolveBootstrapElement({
      locale: "en",
      loadCatalog: async () => {
        throw new TypeError(
          "Failed to fetch dynamically imported module: https://owlspace.test/assets/en-broken.js",
        );
      },
      children: h("div", null, "Loaded App"),
      onReload: () => {
        reloads += 1;
      },
    });
    await act(async () => {
      root.render(element);
    });
    assert.match(
      dom.container.textContent,
      /OwlSpace could not load this page/,
    );
    assert.match(dom.container.textContent, /Reload OwlSpace/);
    assert.equal(
      reloads,
      0,
      "bootstrap recovery must never auto-reload in a loop",
    );
    const inlineStyles = dom.findAll(dom.container, (node) =>
      node.attributes?.has?.("style"),
    );
    assert.equal(inlineStyles.length, 0, "zero inline style attributes");

    const reloadButton = dom.findAll(
      dom.container,
      (node) => node.tagName === "BUTTON",
    )[0];
    assert.ok(reloadButton);
    await act(async () => {
      dom.reactProps(reloadButton).onClick();
    });
    assert.equal(reloads, 1);

    const zhElement = await resolveBootstrapElement({
      locale: "zh",
      loadCatalog: async () => {
        throw new Error("chunk network error");
      },
      children: h("div", null, "Loaded App"),
      onReload: () => {
        reloads += 1;
      },
    });
    await act(async () => {
      root.render(zhElement);
    });
    assert.match(dom.container.textContent, /无法加载此页面/);
    assert.match(dom.container.textContent, /重新加载 OwlSpace/);
  } finally {
    await act(() => root.unmount());
  }
});

test("CONNECTING focus at 100ms + onopen at 250ms (including inside 750ms coalesce window) completes post-open fence and revalidates at 61s, 180s, and 600s", async () => {
  const { Event, EventTarget } = globalThis;
  const flushTicks = async () => {
    for (let i = 0; i < 12; i += 1) await Promise.resolve();
  };

  for (const withPriorCompletedClose of [false, true]) {
    let clock = 0;
    let seq = 0;
    const timers = new Map();
    const host = Object.assign(new EventTarget(), {
      document: Object.assign(new EventTarget(), {
        visibilityState: "visible",
      }),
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
          files: async () => true,
          domains: async () => {
            domainRefreshes += 1;
            return true;
          },
          channels: async () => true,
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
      () => clock,
    );

    if (withPriorCompletedClose) {
      // Simulate an initial disconnect at 50ms whose recovery completes inside the 750ms window,
      // followed by reconnect at 100ms in CONNECTING + another focus during CONNECTING.
      clock = 50;
      sockets[0].readyState = 3;
      sockets[0].onclose();
      await flushTicks();
      assert.equal(revalidations, 1);
      assert.equal(domainRefreshes, 1);

      clock = 100;
      host.dispatchEvent(new Event("focus"));
      assert.equal(sockets.length, 2);
      assert.equal(sockets[1].readyState, 0);
      host.dispatchEvent(new Event("focus"));
      await flushTicks();
      assert.equal(
        revalidations,
        1,
        "CONNECTING focus must defer to upcoming onopen",
      );

      clock = 250;
      sockets[1].readyState = 1;
      sockets[1].onopen();
      await flushTicks();
      assert.equal(
        revalidations,
        2,
        "250ms onopen must execute post-open fence even inside 750ms coalesce window",
      );
      assert.equal(domainRefreshes, 2);
    } else {
      // Cold-start CONNECTING receives focus at 100ms, then opens at 250ms.
      clock = 100;
      host.dispatchEvent(new Event("focus"));
      await flushTicks();
      assert.equal(
        revalidations,
        0,
        "cold-start CONNECTING focus defers to onopen",
      );

      clock = 250;
      sockets[0].readyState = 1;
      sockets[0].onopen();
      await flushTicks();
      assert.equal(revalidations, 1);
      assert.equal(domainRefreshes, 1);
    }

    const baseRevalidations = revalidations;
    const baseDomains = domainRefreshes;
    let step = 0;
    for (const timestamp of [61_000, 180_000, 600_000]) {
      step += 1;
      clock = timestamp;
      host.dispatchEvent(new Event("focus"));
      await flushTicks();
      assert.equal(
        revalidations,
        baseRevalidations + step,
        `stale focus at ${timestamp}ms must revalidate (priorClose=${withPriorCompletedClose})`,
      );
      assert.equal(domainRefreshes, baseDomains + step);
    }

    stop();
  }
});

test("CONNECTING focus at 100ms while a prior recovery is still pending + onopen at 250ms never deadlocks stale focus at 61s, 180s, and 600s", async () => {
  const { Event, EventTarget } = globalThis;
  const flushTicks = async () => {
    for (let i = 0; i < 12; i += 1) await Promise.resolve();
  };

  let clock = 0;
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

  const sockets = [];
  const pendingRevalidations = [];
  let autoResolve = false;
  let revalidations = 0;
  let domainRefreshes = 0;
  const stop = startWorkspaceSocket(
    wid,
    {
      revalidate: () => {
        revalidations += 1;
        if (autoResolve) return Promise.resolve(true);
        return new Promise((resolve) => pendingRevalidations.push(resolve));
      },
      status: () => {},
      refresh: async () => {},
      observe: () => ({
        files: async () => true,
        domains: async () => {
          domainRefreshes += 1;
          return true;
        },
        channels: async () => true,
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
    () => clock,
  );

  // At 50ms, socket 0 closes and kicks off a non-urgent recovery that remains pending in flight.
  clock = 50;
  sockets[0].readyState = 3;
  sockets[0].onclose();
  await flushTicks();
  assert.equal(revalidations, 1);
  assert.equal(pendingRevalidations.length, 1);

  // At 100ms, focus reconnects socket 1 (CONNECTING) and fires focus again while socket 1 is CONNECTING.
  clock = 100;
  host.dispatchEvent(new Event("focus"));
  assert.equal(sockets.length, 2);
  host.dispatchEvent(new Event("focus"));
  await flushTicks();
  assert.equal(revalidations, 1);

  // At 250ms, socket 1 opens while the earlier recovery is STILL pending!
  clock = 250;
  sockets[1].readyState = 1;
  sockets[1].onopen();
  await flushTicks();

  // At 300ms, the old pending recovery settles; onopen's queued post-open fence must run immediately after.
  clock = 300;
  autoResolve = true;
  pendingRevalidations.shift()(true);
  await flushTicks();
  assert.equal(
    revalidations,
    2,
    "onopen queued urgent fence runs after pending pre-open recovery settles",
  );
  assert.equal(domainRefreshes, 1);

  // Verify 61s, 180s, and 600s stale focus all revalidate cleanly.
  let step = 0;
  for (const timestamp of [61_000, 180_000, 600_000]) {
    step += 1;
    clock = timestamp;
    host.dispatchEvent(new Event("focus"));
    await flushTicks();
    assert.equal(
      revalidations,
      2 + step,
      `stale focus at ${timestamp}ms must revalidate`,
    );
    assert.equal(domainRefreshes, 1 + step);
  }

  stop();
});

test("workspace data 503 during stale focus keeps recovery marked failed so a +10s focus retries and catches an expired 401 session", async (t) => {
  let clock = 3_000_000;
  t.mock.method(Date, "now", () => clock);
  const dom = createTestDom();
  dom.document.cookie = "";
  Object.assign(dom.window, {
    navigator: { onLine: true },
    location: new URL("https://owlspace.test/app/boards"),
    matchMedia: () => ({
      matches: false,
      addEventListener() {},
      removeEventListener() {},
    }),
  });

  const sockets = [];
  class MockWebSocket {
    constructor(url) {
      this.url = url;
      this.readyState = 0;
      sockets.push(this);
    }
    close() {
      this.readyState = 3;
      this.onclose?.();
    }
  }

  let sessionValid = true;
  let cardsFail503 = false;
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
      WebSocket: MockWebSocket,
      navigator: dom.window.navigator,
      location: dom.window.location,
      fetch: async (input) => {
        const req =
          input instanceof globalThis.Request
            ? input
            : new globalThis.Request(input);
        const { pathname } = new URL(req.url);
        requestedPaths.push(pathname);
        if (pathname === "/api/browser/auth/session") {
          if (!sessionValid) {
            return new globalThis.Response(null, { status: 401 });
          }
          return globalThis.Response.json({
            account_id: accountId,
            display_name: "Maya Lin",
            email: "maya@owlfoundry.org",
            csrf_token: "csrf-partial-503",
            must_change_password: false,
            organizations: [org],
            capabilities: capabilitiesPayload,
          });
        }
        if (pathname.endsWith("/cards")) {
          if (cardsFail503) {
            return globalThis.Response.json(
              { code: "unavailable" },
              { status: 503 },
            );
          }
          return globalThis.Response.json([]);
        }
        return globalThis.Response.json([]);
      },
    },
    { dom },
  );

  const { QueryClientProvider, useQuery } =
    await import("@tanstack/react-query");
  const { queryClient, clearIdentity, useSession } = await vite.ssrLoadModule(
    "/src/api/session.ts",
  );
  const { cardsOptions } = await vite.ssrLoadModule("/src/api/boards.ts");
  const { useWorkspaceSocket } = await vite.ssrLoadModule("/src/api/ws.ts");

  const scope = { org: oid, workspace: wid };
  let observedSession;
  function PartialOutageProbe() {
    const session = useSession();
    observedSession = session.data;
    useWorkspaceSocket(
      session.data ? oid : undefined,
      session.data ? wid : undefined,
    );
    useQuery({
      ...cardsOptions(scope, true),
      enabled: Boolean(session.data),
    });
    return null;
  }

  try {
    clearIdentity(false);
    await act(async () => {
      root.render(
        h(QueryClientProvider, { client: queryClient }, h(PartialOutageProbe)),
      );
    });
    await flush();
    await act(async () => {
      sockets[0].readyState = 1;
      sockets[0].onopen();
    });
    await flush();
    assert.equal(observedSession?.account_id, accountId);

    // At +65s, stale focus gets session 200 + cards 503 -> must NOT stamp a clean full sync!
    clock += 65_000;
    cardsFail503 = true;
    requestedPaths.length = 0;
    await act(async () => {
      dom.window.dispatchEvent({ type: "focus", bubbles: false });
    });
    await flush();
    assert.ok(requestedPaths.some((path) => path.endsWith("/cards")));

    // Only +10s later (< 60s), session expires to 401 and user triggers pure focus while WS stays OPEN.
    clock += 10_000;
    sessionValid = false;
    cardsFail503 = false;
    requestedPaths.length = 0;
    await act(async () => {
      dom.window.dispatchEvent({ type: "focus", bubbles: false });
    });
    await flush();

    assert.ok(
      requestedPaths.includes("/api/browser/auth/session"),
      "+10s focus after cards 503 must retry session + workspace recovery immediately",
    );
    assert.equal(
      observedSession,
      null,
      "expired 401 session is caught on the +10s retry focus",
    );
  } finally {
    await act(() => root.unmount());
    clearIdentity(false);
  }
});

test("non-WS route recovers from initial /auth/session 503 on +70s window.focus", async (t) => {
  let clock = 4_000_000;
  t.mock.method(Date, "now", () => clock);
  const dom = createTestDom();
  dom.document.cookie = "";
  Object.assign(dom.window, {
    navigator: { onLine: true, languages: ["en"] },
    location: new URL("https://owlspace.test/login"),
    history: { state: null },
    getComputedStyle: () => ({ getPropertyValue: () => "" }),
    matchMedia: () => ({
      matches: false,
      addEventListener() {},
      removeEventListener() {},
    }),
  });

  let sessionOutage = true;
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
      navigator: dom.window.navigator,
      location: dom.window.location,
      matchMedia: dom.window.matchMedia,
      getComputedStyle: dom.window.getComputedStyle,
      fetch: async (input) => {
        const req =
          input instanceof globalThis.Request
            ? input
            : new globalThis.Request(input);
        const { pathname } = new URL(req.url);
        requestedPaths.push(pathname);
        if (pathname === "/api/browser/auth/session") {
          if (sessionOutage) {
            return globalThis.Response.json(
              { code: "unavailable" },
              { status: 503 },
            );
          }
          return new globalThis.Response(null, { status: 401 });
        }
        if (pathname === "/api/browser/capabilities") {
          return globalThis.Response.json(capabilitiesPayload);
        }
        if (pathname === "/api/browser/setup") {
          return new globalThis.Response(null, { status: 204 });
        }
        return globalThis.Response.json({});
      },
    },
    { dom },
  );

  const { QueryClientProvider } = await import("@tanstack/react-query");
  const { queryClient, clearIdentity } = await vite.ssrLoadModule(
    "/src/api/session.ts",
  );
  const { LocaleProvider } = await vite.ssrLoadModule("/src/i18n/provider.tsx");
  const { InstallProvider } = await vite.ssrLoadModule(
    "/src/platform/install.tsx",
  );
  const { App } = await vite.ssrLoadModule("/src/App.tsx");

  const installSnapshot = { canPrompt: false, installed: false };
  const installController = {
    snapshot: () => installSnapshot,
    subscribe: () => () => {},
    prompt: async () => {},
    dispose: () => {},
  };

  try {
    clearIdentity(false);
    await act(async () => {
      root.render(
        h(
          QueryClientProvider,
          { client: queryClient },
          h(
            LocaleProvider,
            null,
            h(
              InstallProvider,
              { controller: installController },
              h(MemoryRouter, { initialEntries: ["/login"] }, h(App)),
            ),
          ),
        ),
      );
    });
    await flush();
    assert.match(
      dom.container.textContent,
      /Connection interrupted/,
      "initial /auth/session 503 renders Connection interrupted with authenticated === undefined",
    );

    // Backend recovers; at +70s user focuses /login -> must revalidate /auth/session and load login UI.
    sessionOutage = false;
    requestedPaths.length = 0;
    clock += 70_000;
    await act(async () => {
      dom.window.dispatchEvent({ type: "focus", bubbles: false });
    });
    await flush();

    assert.ok(
      requestedPaths.includes("/api/browser/auth/session"),
      "+70s focus on non-WS route must call revalidateSession even after initial 503",
    );
    assert.ok(
      requestedPaths.includes("/api/browser/capabilities"),
      "recovered 401 session automatically enables anonymous /capabilities fetch",
    );
    assert.doesNotMatch(dom.container.textContent, /Connection interrupted/);
  } finally {
    await act(() => root.unmount());
    clearIdentity(false);
  }
});
