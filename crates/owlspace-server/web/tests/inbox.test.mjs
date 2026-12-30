import { workspaceKey } from "../src/api/query-keys.ts";
import assert from "node:assert/strict";
import { test } from "node:test";
import { act, createElement } from "react";
import { notifyManager, QueryClientProvider } from "@tanstack/react-query";
import { MemoryRouter, useLocation } from "react-router";
import {
  defaultSectionOpen,
  inboxCategories,
  inboxView,
  noticeActions,
  noticeShortcut,
  pushState,
} from "../src/api/inbox-view.ts";
import { lifecycleHarness } from "./lifecycle-harness.mjs";
import { createTestDom } from "./test-dom.mjs";

test("Inbox supports active, unread and done; obsolete tabs fall back to active", () => {
  const view = (query) => inboxView(new globalThis.URLSearchParams(query));
  assert.deepEqual(view(""), {
    archived: false,
    unreadOnly: false,
  });
  for (const category of inboxCategories)
    assert.deepEqual(view(`tab=${category}&unread=1`), {
      archived: false,
      unreadOnly: true,
    });
  assert.deepEqual(view("tab=done&unread=1"), {
    archived: true,
    unreadOnly: false,
  });
  assert.equal(view("unread=1").unreadOnly, true);
});

test("lower-priority previews open for unread filtering or a wide layout, while a solo section stays visible", () => {
  const defaults = {
    unreadOnly: false,
    hasUnread: false,
    wide: false,
    first: false,
  };
  assert.equal(defaultSectionOpen("needs_action", defaults), true);
  assert.equal(defaultSectionOpen("mention", defaults), true);
  assert.equal(defaultSectionOpen("system", defaults), false);
  assert.equal(
    defaultSectionOpen("system", { ...defaults, hasUnread: true }),
    true,
  );
  assert.equal(defaultSectionOpen("update", defaults), false);
  assert.equal(defaultSectionOpen("update", { ...defaults, wide: true }), true);
  assert.equal(
    defaultSectionOpen("update", { ...defaults, first: true }),
    true,
  );
  for (const category of inboxCategories)
    assert.equal(
      defaultSectionOpen(category, { ...defaults, unreadOnly: true }),
      true,
    );
});

test("the action model never moves a closed decision back to the active Inbox", () => {
  const unread = { read_at: null };
  const read = { read_at: "seen" };
  assert.deepEqual(noticeActions(unread, false), ["read", "done"]);
  assert.deepEqual(noticeActions(read, false), ["done"]);
  assert.deepEqual(noticeActions(read, true), ["reopen"]);
  assert.deepEqual(noticeActions(unread, true), ["read", "reopen"]);
  assert.deepEqual(
    noticeActions({ ...read, gate_id: "gate", resolved_at: "closed" }, true),
    [],
  );
  assert.deepEqual(
    noticeActions({ ...unread, gate_id: "gate", resolved_at: "closed" }, true),
    ["read"],
  );
  assert.equal(noticeShortcut("r", unread, false), "read");
  assert.equal(noticeShortcut("e", read, true), "reopen");
  assert.equal(
    noticeShortcut(
      "e",
      { ...read, gate_id: "gate", resolved_at: "closed" },
      true,
    ),
    null,
  );
});

test("notification preferences distinguish device eligibility from subscription state", () => {
  const base = {
    vapid: true,
    needsHomeScreen: false,
    supported: true,
    enabled: true,
  };
  assert.equal(pushState(base), "enabled");
  assert.equal(pushState({ ...base, enabled: false }), "disabled");
  assert.equal(pushState({ ...base, enabled: undefined }), "pending");
  assert.equal(pushState({ ...base, vapid: false }), "notConfigured");
  assert.equal(
    pushState({ ...base, needsHomeScreen: true, supported: false }),
    "homeScreen",
  );
  assert.equal(pushState({ ...base, supported: false }), "unsupported");
});

const inboxScope = { org: "design", workspace: "studio" };
const head = {
  id: "headline",
  category: "system",
  anchor_kind: "workspace",
  anchor_id: "studio",
  source_kind: "workspace",
  reason: "system",
  title: "Delivery report",
  body: "The overnight report is ready.",
  created_at: "2026-12-28T15:10:00Z",
  read_at: null,
};
const older = {
  ...head,
  id: "older",
  title: "Earlier report",
  created_at: "2026-12-27T15:10:00Z",
  read_at: "2026-12-28T19:00:00Z",
};
const section = {
  category: "system",
  total_groups: 1,
  unread_groups: 1,
  next_cursor: null,
  groups: [
    {
      category: "system",
      total_notices: 2,
      unread_notices: 1,
      anchor_kind: "workspace",
      anchor_id: "studio",
      latest_notice: head,
    },
  ],
};

test("icon actions, grouped rows, and inline details target individual notices without duplicate controls", async (t) => {
  const dom = createTestDom();
  const { vite, root } = await lifecycleHarness(
    t,
    { ResizeObserver: dom.window.ResizeObserver, Element: dom.HTMLElement },
    { dom },
  );
  const { Inbox } = await vite.ssrLoadModule("/src/pages/Inbox.tsx");
  const { queryClient, api } = await vite.ssrLoadModule("/src/api/session.ts");
  const response = (data) => ({ data, response: new globalThis.Response() });
  const reads = [];
  const writes = [];
  const ok = () => ({
    response: new globalThis.Response(null, { status: 204 }),
  });
  t.mock.method(api, "GET", (path, args) => {
    const query = args?.params?.query;
    reads.push({ path, query });
    if (path.endsWith("inbox/sections"))
      return response({
        unread_group_count: 1,
        sections: query.unread_only ? [] : [section],
      });
    if (path.endsWith("inbox/notices"))
      return response({ notices: [head, older], next_cursor: null });
    return response([]);
  });
  t.mock.method(api, "POST", (path, args) => {
    writes.push([path.split("/").at(-1), args.body.notification_ids]);
    return ok();
  });
  notifyManager.setScheduler(globalThis.queueMicrotask);
  try {
    queryClient.setQueryData(
      workspaceKey(inboxScope, "inbox", "sections", { unreadOnly: false }),
      {
        unread_group_count: 1,
        sections: [section],
      },
    );
    await act(async () =>
      root.render(
        createElement(
          QueryClientProvider,
          { client: queryClient },
          createElement(
            MemoryRouter,
            { initialEntries: ["/inbox"] },
            createElement(Inbox, {
              org: { organization_id: "design" },
              workspace: { workspace_id: "studio" },
              tenancy: "single_organization",
              account: "alex",
            }),
          ),
        ),
      ),
    );
    const find = (predicate) => dom.findAll(dom.container, predicate)[0];
    const title = (id) =>
      find((node) => node.getAttribute("id") === `inbox-notice-${id}`);
    const hasClass = (node, name) =>
      node.getAttribute("class")?.split(" ").includes(name);
    const byClass = (name) => find((node) => hasClass(node, name));
    const row = (id) =>
      find((node) => node.getAttribute("data-inbox-row") === id);
    const icons = (id) =>
      dom.findAll(row(id), (node) => hasClass(node, "inbox-quick-action"));
    const labels = (id) =>
      icons(id).map((node) => node.getAttribute("aria-label"));
    const click = (node) => act(async () => dom.reactProps(node).onClick({}));
    const press = (node, key, modifiers = {}) =>
      act(async () =>
        dom
          .reactProps(node)
          .onKeyDown({ key, preventDefault() {}, ...modifiers }),
      );
    assert.ok(title("headline"));
    assert.equal(title("headline").getAttribute("aria-keyshortcuts"), "R E");
    assert.deepEqual(labels("headline"), ["Mark as read", "Archive notice"]);
    assert.ok(icons("headline").every((button) => button.textContent === ""));
    assert.deepEqual(
      dom
        .findAll(row("headline"), (node) => hasClass(node, "tooltip"))
        .map((node) => node.textContent),
      ["Mark as read (R)", "Archive notice (E)"],
    );
    assert.equal(
      dom.findAll(row("headline"), (node) => hasClass(node, "action-menu"))
        .length,
      0,
    );
    assert.match(
      byClass("inbox-group-toggle").getAttribute("aria-label"),
      /2 notices · 1 unread/,
    );
    await click(byClass("inbox-group-toggle"));
    await act(async () =>
      queryClient.refetchQueries({
        queryKey: workspaceKey(inboxScope, "inbox", "anchor"),
      }),
    );
    assert.ok(title("older"));
    assert.deepEqual(labels("older"), ["Archive notice"]);
    assert.equal(title("older").getAttribute("aria-keyshortcuts"), "E");
    assert.deepEqual(writes, []);
    await press(title("headline"), "r", { metaKey: true });
    assert.deepEqual(writes, []);
    await click(title("headline"));
    assert.ok(byClass("inbox-detail"));
    assert.deepEqual(labels("headline"), []);
    assert.deepEqual(
      dom
        .findAll(
          byClass("inbox-detail-actions"),
          (node) => node.tagName === "BUTTON",
        )
        .map((node) => node.textContent),
      ["Mark as read", "Archive notice", "Collapse"],
    );
    assert.deepEqual(writes, [["read", ["headline"]]]);
    await act(async () =>
      dom
        .reactProps(
          find((node) => node.getAttribute("data-inbox-row") === "headline"),
        )
        .onKeyDown({ key: "Escape", stopPropagation() {} }),
    );
    assert.equal(byClass("inbox-detail"), undefined);
    await click(icons("older")[0]);
    assert.deepEqual(writes.at(-1), ["done", ["older"]]);
    await press(title("older"), "e");
    assert.deepEqual(writes.at(-1), ["done", ["older"]]);
    await click(byClass("inbox-filter"));
    await act(async () =>
      queryClient.refetchQueries({
        queryKey: workspaceKey(inboxScope, "inbox", "sections", {
          unreadOnly: true,
        }),
      }),
    );
    assert.ok(
      reads.some(
        ({ path, query }) =>
          path.endsWith("inbox/sections") && query.unread_only,
      ),
    );
    assert.equal(title("headline"), undefined);
    assert.ok(find((node) => node.nodeValue === "No unread notices"));
    assert.ok(find((node) => node.nodeValue === "Show all notices"));
  } finally {
    await act(async () => root.unmount());
    queryClient.clear();
    notifyManager.setScheduler((callback) =>
      globalThis.setTimeout(callback, 0),
    );
  }
});

async function mountInbox(t, { get, restore, seed }) {
  let cleanup;
  t.after(() => cleanup?.());
  const dom = createTestDom();
  const { vite, root } = await lifecycleHarness(
    t,
    { ResizeObserver: dom.window.ResizeObserver, Element: dom.HTMLElement },
    { dom },
  );
  const { Inbox } = await vite.ssrLoadModule("/src/pages/Inbox.tsx");
  const { WorkHistory } = await vite.ssrLoadModule(
    "/src/shell/WorkHistory.tsx",
  );
  const { queryClient, api } = await vite.ssrLoadModule("/src/api/session.ts");
  const find = (predicate) => dom.findAll(dom.container, predicate)[0];
  dom.document.getElementById = (id) =>
    find((node) => node.getAttribute("id") === id) ?? null;
  const focus = [];
  dom.HTMLElement.prototype.focus = function () {
    focus.push(this);
  };
  dom.HTMLElement.prototype.scrollIntoView = () => {};
  t.mock.method(api, "GET", (path, args) => ({
    data: get(path, args?.params?.query),
    response: new globalThis.Response(),
  }));
  notifyManager.setScheduler(globalThis.queueMicrotask);
  cleanup = async () => {
    await act(async () => root.unmount());
    queryClient.clear();
    notifyManager.setScheduler((callback) =>
      globalThis.setTimeout(callback, 0),
    );
  };
  function ReturnEntry({ children }) {
    const location = useLocation();
    return createElement(
      WorkHistory.Provider,
      { value: restore && location.key === "default" ? { restore } : null },
      children,
    );
  }
  seed?.(queryClient);
  await act(async () =>
    root.render(
      createElement(
        QueryClientProvider,
        { client: queryClient },
        createElement(
          MemoryRouter,
          { initialEntries: ["/inbox"] },
          createElement(
            ReturnEntry,
            null,
            createElement(Inbox, {
              org: { organization_id: "design" },
              workspace: { workspace_id: "studio" },
              tenancy: "single_organization",
              account: "alex",
            }),
          ),
        ),
      ),
    ),
  );
  return {
    dom,
    queryClient,
    find,
    focus,
    title: (id) => dom.document.getElementById(`inbox-notice-${id}`),
  };
}

test("returning from work keeps focus on a child in a previously collapsed, paged section", async (t) => {
  const readHead = { ...head, read_at: older.read_at };
  const first = {
    ...section,
    total_groups: 2,
    unread_groups: 0,
    next_cursor: "more-system",
    groups: [
      {
        ...section.groups[0],
        total_notices: 1,
        unread_notices: 0,
        anchor_id: "root",
        latest_notice: { ...readHead, id: "first-system", anchor_id: "root" },
      },
    ],
  };
  const more = {
    ...first,
    next_cursor: null,
    groups: [
      { ...section.groups[0], unread_notices: 0, latest_notice: readHead },
    ],
  };
  const important = {
    ...section,
    category: "needs_action",
    next_cursor: null,
    groups: [
      {
        ...section.groups[0],
        category: "needs_action",
        total_notices: 1,
        latest_notice: { ...head, id: "important", category: "needs_action" },
      },
    ],
  };
  const initial = { unread_group_count: 1, sections: [important, first] };
  const group = "workspace:studio:system";
  const tailKey = workspaceKey(inboxScope, "inbox", "section-pages", {
    category: "system",
    unreadOnly: false,
    cursor: "more-system",
  });
  const anchorKey = workspaceKey(inboxScope, "inbox", "anchor", {
    anchorKey: group,
    unreadOnly: false,
  });
  const headPage = { notices: [readHead], next_cursor: "more-notices" };
  const childPage = { notices: [older], next_cursor: null };
  let tailRequests = 0;
  const { dom, queryClient, find, focus, title } = await mountInbox(t, {
    restore: {
      kind: "inbox",
      group,
      groupPage: 1,
      noticeId: older.id,
      noticePage: 1,
      scrollTop: 70,
    },
    seed(client) {
      client.setQueryData(
        workspaceKey(inboxScope, "inbox", "sections", { unreadOnly: false }),
        initial,
      );
      client.setQueryData(tailKey, {
        pages: [more],
        pageParams: ["more-system"],
      });
      client.setQueryData(anchorKey, {
        pages: [headPage, childPage],
        pageParams: [null, "more-notices"],
      });
    },
    get(path, query) {
      if (path.endsWith("/sections")) {
        if (!query.cursor) return initial;
        tailRequests += 1;
        return { unread_group_count: 1, sections: [more] };
      }
      if (path.endsWith("/notices")) return query.cursor ? childPage : headPage;
      return [];
    },
  });
  const system = dom.document.getElementById("inbox-section-system");
  assert.equal(system.getAttribute("aria-expanded"), "true");
  assert.ok(title(older.id));
  assert.deepEqual(
    focus.map((node) => node.getAttribute("id")),
    [`inbox-notice-${older.id}`],
  );
  const before = tailRequests;
  await act(async () => queryClient.invalidateQueries({ queryKey: tailKey }));
  assert.equal(tailRequests, before + 1);
  assert.ok(focus[0] === title(older.id), "the focused row remains mounted");
  const toggle = find(
    (node) => node.getAttribute("class") === "inbox-group-toggle",
  );
  await act(async () => dom.reactProps(toggle).onClick({}));
  assert.ok(!title(older.id), "the user can collapse the restored group");
  assert.equal(system.getAttribute("aria-expanded"), "true");
});

test("group headlines preserve distinct channel and card notice reasons", async (t) => {
  const channel = {
    ...head,
    id: "chat",
    category: "mention",
    anchor_kind: "channel",
    anchor_id: "release",
    reason: "channel_mention",
    title: null,
    body: null,
  };
  const card = {
    ...head,
    id: "card-notice",
    category: "mention",
    anchor_kind: "card",
    anchor_id: "card",
    reason: "card_comment_mention",
    title: "Can you review the copy?",
    body: null,
  };
  const initial = {
    unread_group_count: 2,
    sections: [
      {
        ...section,
        category: "mention",
        total_groups: 2,
        unread_groups: 2,
        groups: [channel, card].map((notice) => ({
          ...section.groups[0],
          category: "mention",
          anchor_kind: notice.anchor_kind,
          anchor_id: notice.anchor_id,
          total_notices: 1,
          latest_notice: notice,
          ...(notice === card
            ? { card_title: "Launch notes", card_number: 42 }
            : {}),
        })),
      },
    ],
  };
  const channels = [{ id: "release", name: "release", kind: "public" }];
  const { dom, title } = await mountInbox(t, {
    seed(client) {
      client.setQueryData(
        workspaceKey(inboxScope, "inbox", "sections", { unreadOnly: false }),
        initial,
      );
      client.setQueryData(
        workspaceKey(inboxScope, "channels", "list"),
        channels,
      );
    },
    get(path) {
      if (path.endsWith("/sections")) return initial;
      if (path.endsWith("/channels")) return channels;
      return [];
    },
  });
  const parts = (id) =>
    dom
      .findAll(
        title(id),
        (node) =>
          node.tagName === "STRONG" ||
          node.getAttribute("class") === "inbox-reason",
      )
      .map((node) => node.textContent);
  assert.deepEqual(parts(channel.id), ["#release", "Channel reply or mention"]);
  assert.deepEqual(parts(card.id), [
    "#42 Launch notes",
    "Can you review the copy?",
  ]);
});
