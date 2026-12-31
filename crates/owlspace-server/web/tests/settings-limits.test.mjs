import { accountKey, orgKey, workspaceKey } from "../src/api/query-keys.ts";
import assert from "node:assert/strict";
import { test } from "node:test";
import { setImmediate } from "node:timers/promises";
import { URL } from "node:url";
import { QueryClientProvider } from "@tanstack/react-query";
import { act, createElement as h, useState } from "react";
import { createMemoryRouter, RouterProvider, useLocation } from "react-router";
import { lifecycleHarness } from "./lifecycle-harness.mjs";
import { createTestDom } from "./test-dom.mjs";

const { Response } = globalThis;

const orgAId = "0194f320-1001-7000-8000-000000000000";
const orgBId = "0194f320-1002-7000-8000-000000000000";
const hiddenOrgId = "0194f320-1999-7000-8000-000000000000";
const ws1Id = "0194f320-2001-7000-8000-000000000000";
const accountId = "0194f320-9001-7000-8000-000000000000";
const member2Id = "0194f320-9002-7000-8000-000000000000";

const makeWs = (id, name, effectiveRole = "admin", lifecycle = "active") => ({
  workspace_id: id,
  name,
  is_default: id === ws1Id,
  lifecycle,
  effective_role: effectiveRole,
  default_access: "all_members",
});

const makeOrg = (id, name, role, workspaces, suspended = false) => ({
  organization_id: id,
  name,
  kind: "team",
  role,
  suspended,
  workspaces,
});

const makeSession = (organizations) => ({
  account_id: accountId,
  display_name: "Alex Chen",
  email: "alex@example.test",
  avatar_url: null,
  csrf_token: "csrf-fixture",
  must_change_password: false,
  organizations,
});

const makeOrgUsage = (overrides = {}) => ({
  space_files: {
    used: 100 * 1024 * 1024,
    reserved: 20 * 1024 * 1024,
    limit: 1024 * 1024 * 1024,
    max_file_size_bytes: 256 * 1024 * 1024,
  },
  chat_files: {
    used: 12 * 1024 * 1024,
    reserved: 4 * 1024 * 1024,
    limit: 512 * 1024 * 1024,
    max_file_size_bytes: 64 * 1024 * 1024,
    attachment_cap: 16,
    retention_seconds: 30 * 86400,
  },
  replay_retention_days: 30,
  audit_retention_days: 90,
  manage_url: `/example/orgs/${orgAId}`,
  seats: { used: 4, limit: 10 },
  workspaces: { used: 2, limit: 5 },
  machines: { used: 3, limit: null },
  agents: { used: 6, limit: 20 },
  schedules: 3,
  event_triggers: 5,
  space_file_drives: {
    organization: {
      used: 40 * 1024 * 1024,
      reserved: 0,
      limit: 1024 * 1024 * 1024,
      max_file_size_bytes: 256 * 1024 * 1024,
    },
    workspace: { used: 50 * 1024 * 1024, reserved: 20 * 1024 * 1024 },
    personal: { used: 10 * 1024 * 1024, reserved: 0 },
    external_bytes: 50 * 1024 * 1024,
    default_personal_file_quota_bytes: 512 * 1024 * 1024,
    workspaces: [
      {
        workspace_id: ws1Id,
        used: 50 * 1024 * 1024,
        reserved: 20 * 1024 * 1024,
        limit: 512 * 1024 * 1024,
        max_file_size_bytes: 256 * 1024 * 1024,
      },
    ],
    members: [
      {
        account_id: member2Id,
        used: 10 * 1024 * 1024,
        reserved: 0,
        limit: 512 * 1024 * 1024,
        max_file_size_bytes: 256 * 1024 * 1024,
      },
    ],
    next_workspace_after: null,
    next_member_after: null,
  },
  ...overrides,
});

const makeWorkspaceUsage = (overrides = {}) => ({
  space_files: {
    used: 50 * 1024 * 1024,
    reserved: 10 * 1024 * 1024,
    limit: 512 * 1024 * 1024,
    max_file_size_bytes: 256 * 1024 * 1024,
  },
  chat_files: {
    used: 8 * 1024 * 1024,
    reserved: 4 * 1024 * 1024,
    limit: 512 * 1024 * 1024,
    max_file_size_bytes: 64 * 1024 * 1024,
    attachment_cap: 16,
    retention_seconds: 30 * 86400,
  },
  replay_retention_days: 30,
  audit_retention_days: null,
  manage_url: null,
  machines: 2,
  agents: 4,
  schedules: { used: 2, limit: 10 },
  event_triggers: { used: 3, limit: 15 },
  min_schedule_interval_seconds: 300,
  automation_run_retention_days: 14,
  ...overrides,
});

class DomFormData extends globalThis.FormData {
  constructor(dom, form) {
    super();
    if (!form) return;
    for (const el of dom.findAll(
      form,
      (n) =>
        n.tagName === "INPUT" ||
        n.tagName === "SELECT" ||
        n.tagName === "TEXTAREA",
    )) {
      const name = el.name || el.getAttribute("name");
      if (!name) continue;
      const props = dom.reactProps(el);
      this.append(name, String(el.value ?? props?.value ?? ""));
    }
  }
}

async function flush(turns = 2) {
  await act(async () => {
    for (let i = 0; i < turns; i += 1) await setImmediate();
  });
}

async function waitFor(check, label, timeoutMs = 1500) {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    if (check()) return;
    await flush(1);
  }
  assert.ok(check(), `Timed out waiting for: ${label}`);
}

const dialogs = (dom) =>
  dom.findAll(dom.container, (el) => el.tagName === "DIALOG");

const button = (dom, label, scope = dom.container) =>
  dom.findAll(
    scope,
    (el) => el.tagName === "BUTTON" && el.textContent === label,
  )[0];

function installBrowserShims(dom) {
  dom.window.navigator = { userAgent: "Mozilla/5.0" };
  dom.window.matchMedia = () => ({
    matches: false,
    addEventListener() {},
    removeEventListener() {},
  });
}

for (const change of ["first page changes", "reset is called"]) {
  test(`storage pagination ignores a stale rejection when ${change}`, async (t) => {
    const { vite, root } = await lifecycleHarness(t);
    const { useSignaturePagedRows } = await vite.ssrLoadModule(
      "/src/pages/files/useSignaturePagedRows.ts",
    );
    const oldPage = Promise.withResolvers();
    const newPage = Promise.withResolvers();
    const loadPage = t.mock.fn(() => newPage.promise);
    loadPage.mock.mockImplementationOnce(() => oldPage.promise);
    let pager;
    function Probe({ head }) {
      pager = useSignaturePagedRows({
        scope: orgAId,
        first: { rows: [head], nextAfter: head },
        rowId: (row) => row,
        loadPage,
      });
      return null;
    }
    const render = (head) => act(async () => root.render(h(Probe, { head })));
    try {
      await render("first");
      await act(async () => void pager.loadMore());
      assert.equal(pager.pending, true);
      const head = change === "reset is called" ? "first" : "changed";
      if (head === "first") await act(async () => pager.reset());
      else await render(head);
      assert.equal(pager.pending, false);
      assert.equal(pager.error, null);

      await act(async () => void pager.loadMore());
      assert.equal(loadPage.mock.callCount(), 2);
      assert.deepEqual(loadPage.mock.calls[1].arguments, [head]);
      assert.equal(pager.pending, true);
      await act(async () => oldPage.reject(new Error("stale request")));
      assert.equal(pager.pending, true);
      assert.equal(pager.error, null);
      assert.deepEqual(pager.rows, [head]);

      await act(async () =>
        newPage.resolve({ rows: ["next"], nextAfter: "next" }),
      );
      assert.equal(pager.pending, false);
      assert.equal(pager.error, null);
      assert.deepEqual(pager.rows, [head, "next"]);

      const currentError = new Error("current request");
      loadPage.mock.mockImplementation(() => Promise.reject(currentError));
      await act(async () => void pager.loadMore());
      assert.equal(pager.error, currentError);
      await act(async () => pager.reset());
      assert.equal(pager.error, null);
      assert.deepEqual(pager.rows, [head]);
    } finally {
      await act(async () => root.unmount());
    }
  });
}

test("organizationBadges filters to visible orgs, validates same-origin actions, and SettingsShell guards badge actions", async (t) => {
  const dom = createTestDom();
  installBrowserShims(dom);
  const orgA = makeOrg(orgAId, "Alpha Team", "owner", [
    makeWs(ws1Id, "Studio", "admin"),
  ]);
  const orgB = makeOrg(orgBId, "Bravo Labs", "member", []);
  const session = makeSession([orgA, orgB]);
  const assigned = [];

  const { vite, root } = await lifecycleHarness(
    t,
    {
      HTMLElement: dom.HTMLElement,
      CSS: { supports: () => false },
      navigator: dom.window.navigator,
      location: {
        origin: "https://owlspace.test",
        assign: (href) => assigned.push(href),
        replace: (href) => assigned.push(href),
      },
      fetch: async (request) => {
        const path = new URL(request.url).pathname;
        if (path.endsWith("/auth/session")) return Response.json(session);
        return Response.json({});
      },
    },
    { dom },
  );

  const { organizationBadges } = await vite.ssrLoadModule(
    "/src/shell/extension-surfaces.ts",
  );
  const { SettingsShell } = await vite.ssrLoadModule(
    "/src/shell/SettingsShell.tsx",
  );
  const { queryClient, revalidateSession } = await vite.ssrLoadModule(
    "/src/api/session.ts",
  );
  await revalidateSession();

  const resolved = organizationBadges(
    [
      {
        organization_id: orgAId,
        label: "Growth",
        tone: "accent",
        action_label: "Manage",
        action_href: `/example/orgs/${orgAId}`,
      },
      {
        organization_id: orgBId,
        label: "Eval",
        tone: "unknown_tone",
        action_label: "Phish",
        action_href: "https://evil.example/steal",
      },
      {
        organization_id: hiddenOrgId,
        label: "Secret",
        tone: "warning",
      },
    ],
    [orgA, orgB],
    "https://owlspace.test",
  );
  assert.equal(resolved.size, 2);
  assert.equal(resolved.has(hiddenOrgId), false);
  assert.deepEqual(resolved.get(orgAId), {
    organizationId: orgAId,
    label: "Growth",
    tone: "accent",
    action: {
      label: "Manage",
      href: `https://owlspace.test/example/orgs/${orgAId}`,
    },
  });
  assert.deepEqual(resolved.get(orgBId), {
    organizationId: orgBId,
    label: "Eval",
    tone: "neutral",
  });
  assert.equal(organizationBadges(undefined, [orgA]).size, 0);

  let setDirty;
  let setCaps;
  const capsWithBadges = {
    auth_owlauth: false,
    auth_local_password: false,
    auth_local_signup: false,
    tenancy_mode: "multi_organization",
    space_files_enabled: false,
    surfaces: [],
    organization_badges: [
      {
        organization_id: orgAId,
        label: "Growth",
        tone: "accent",
        action_label: "Manage",
        action_href: `/example/orgs/${orgAId}`,
      },
    ],
    notices: [],
    web_push_vapid_public_key: null,
  };

  function Host() {
    const [dirty, updateDirty] = useState(false);
    const [caps, updateCaps] = useState(capsWithBadges);
    setDirty = updateDirty;
    setCaps = updateCaps;
    return h(
      SettingsShell,
      {
        target: { scope: "organization", page: "general", org: orgA },
        tenancy: "multi_organization",
        session,
        capabilities: caps,
        recent: ws1Id,
        dirty,
        locked: false,
      },
      () => h("div", null, "Body"),
    );
  }

  const router = createMemoryRouter([{ path: "*", element: h(Host) }], {
    initialEntries: [`/organization/${orgAId}/settings/general`],
  });

  try {
    await act(() =>
      root.render(
        h(
          QueryClientProvider,
          { client: queryClient },
          h(RouterProvider, { router }),
        ),
      ),
    );
    assert.match(dom.container.textContent, /Growth/);
    const manageBtn = button(dom, "Manage");
    assert.ok(manageBtn, "same-origin badge action button renders");

    // Clicking badge action while dirty opens NavigationGuard confirmation instead of navigating immediately.
    await act(async () => {
      setDirty(true);
    });
    await act(async () => {
      dom.reactProps(manageBtn).onClick();
    });
    await waitFor(() => dialogs(dom).length === 1, "badge action confirm");
    assert.deepEqual(assigned, []);
    await act(async () => {
      dom.reactProps(button(dom, "Discard changes", dialogs(dom)[0])).onClick();
    });
    assert.deepEqual(assigned, [
      `https://owlspace.test/example/orgs/${orgAId}`,
    ]);

    const navigation = {
      surface_id: "manage",
      scope: "organization",
      scope_id: orgAId,
      slot: "navigation",
      label: "Manage",
      href: `/example/orgs/${orgAId}`,
    };
    const showLink = async (link) => {
      await act(() => setCaps({ ...capsWithBadges, surfaces: [link] }));
      return dom.findAll(
        dom.container,
        (el) => el.tagName === "BUTTON" && el.textContent === "Manage",
      );
    };
    const actions = await showLink(navigation);
    assert.equal(actions.length, 1);
    const nav = dom.findAll(dom.container, (el) => el.tagName === "NAV")[0];
    assert.equal(actions[0], button(dom, "Manage", nav));
    assert.match(dom.container.textContent, /Growth/);
    assert.equal(
      (await showLink({ ...navigation, href: `${navigation.href}?view=all` }))
        .length,
      2,
    );
    assert.equal(
      (await showLink({ ...navigation, label: "Details" })).length,
      1,
    );
    assert.equal(
      (await showLink({ ...navigation, scope_id: orgBId })).length,
      1,
    );

    await act(() =>
      setCaps({
        ...capsWithBadges,
        surfaces: [{ ...navigation, badge: "  New  ", badge_tone: "warning" }],
      }),
    );
    const sidebarAction = button(dom, "ManageNew", nav);
    assert.ok(sidebarAction);
    assert.deepEqual(
      dom
        .findAll(
          sidebarAction,
          (el) => el.getAttribute?.("class") === "pill pill--warning",
        )
        .map((el) => el.textContent),
      ["New"],
    );
    const switcher = dom.findAll(
      dom.container,
      (el) =>
        el.tagName === "BUTTON" &&
        el.getAttribute("aria-label")?.startsWith("Switch Organization:"),
    )[0];
    await act(() => dom.reactProps(switcher).onClick());
    const optionNames = dom
      .findAll(dom.container, (el) => el.getAttribute?.("role") === "option")
      .map((el) => el.getAttribute("aria-label"));
    assert.deepEqual(optionNames, [
      "Alpha Team",
      "Bravo Labs",
      "Create Organization",
    ]);
    const create = dom.findAll(
      dom.container,
      (el) => el.getAttribute?.("aria-label") === "Create Organization",
    )[0];
    await act(() => dom.reactProps(create).onClick());
    assert.equal(dialogs(dom).length, 1);
    assert.ok(button(dom, "Discard changes", dialogs(dom)[0]));
    await act(() =>
      dom.reactProps(button(dom, "Discard changes", dialogs(dom)[0])).onClick(),
    );
    assert.equal(dialogs(dom).length, 1);
    assert.ok(button(dom, "Create Organization", dialogs(dom)[0]));

    // When organization_badges is omitted, zero badge strip placeholders render.
    await act(async () => {
      setCaps({ ...capsWithBadges, organization_badges: undefined });
    });
    assert.equal(
      dom.findAll(dom.container, (el) =>
        el.className?.includes("org-badge-strip"),
      ).length,
      0,
    );
  } finally {
    await queryClient.cancelQueries();
    await flush(2);
    await act(() => root.unmount());
    router.dispose();
    queryClient.clear();
  }
});

test("work switcher lists only Organizations and creation; extension badges appear on separate navigation", async (t) => {
  const dom = createTestDom();
  dom.HTMLElement.prototype.focus = function () {
    dom.document.activeElement = this;
  };
  installBrowserShims(dom);
  const workspace = makeWs(ws1Id, "Studio");
  const org = makeOrg(orgAId, "Alpha Team", "owner", [workspace]);
  const other = makeOrg(orgBId, "Bravo Labs", "member", []);
  const navigation = {
    key: "example",
    surface_id: "example",
    scope: "organization",
    scope_id: orgAId,
    slot: "sidebar",
    label: "Extension Details",
    href: "/example",
    badge: "  New  ",
    badge_tone: "unknown",
  };
  const { vite, root } = await lifecycleHarness(
    t,
    {
      Element: dom.HTMLElement,
      HTMLElement: dom.HTMLElement,
      CSS: { supports: () => false },
      navigator: dom.window.navigator,
    },
    { dom },
  );
  const { WorkspaceSwitcher } = await vite.ssrLoadModule(
    "/src/shell/WorkspaceSwitcher.tsx",
  );
  const { SurfaceActions } = await vite.ssrLoadModule(
    "/src/shell/SurfaceActions.tsx",
  );
  const opened = [];
  const open = (path) => opened.push(path);
  try {
    await act(() =>
      root.render(
        h(
          "div",
          null,
          h(WorkspaceSwitcher, {
            org,
            workspace,
            tenancy: "multi_organization",
            organizations: [org, other],
            sidebarLinks: [navigation],
            openSurface: open,
            allowCreate: true,
            inbox: false,
            create: () => {},
            createOrg: () => open("create"),
            open,
          }),
          h(SurfaceActions, {
            className: "nav-link",
            links: [
              navigation,
              {
                ...navigation,
                key: "no-badge",
                label: "Another Extension",
                badge: "  ",
                badge_tone: "accent",
              },
            ],
            open,
          }),
        ),
      ),
    );
    const switcher = dom.findAll(
      dom.container,
      (el) =>
        el.tagName === "BUTTON" &&
        el.getAttribute("aria-label")?.startsWith("Switch Organization:"),
    )[0];
    const triggers = dom.findAll(
      dom.container,
      (el) =>
        el.tagName === "BUTTON" &&
        el.getAttribute("aria-label")?.startsWith("Switch "),
    );
    assert.deepEqual(
      triggers.map((el) => el.getAttribute("aria-label")),
      ["Switch Organization: Alpha Team", "Switch Workspace: Studio"],
    );
    await act(() => dom.reactProps(switcher).onClick());
    assert.equal(
      dom.findAll(
        dom.container,
        (el) => el.getAttribute?.("role") === "combobox",
      ).length,
      0,
    );
    const options = dom.findAll(
      dom.container,
      (el) => el.getAttribute?.("role") === "option",
    );
    assert.deepEqual(
      options.map((el) => el.getAttribute("aria-label")),
      ["Alpha Team", "Bravo Labs", "Create Organization"],
    );
    const listbox = dom.document.activeElement;
    assert.equal(listbox.getAttribute("role"), "listbox");
    const panel = listbox.parentNode;
    const active = () => listbox.getAttribute("aria-activedescendant");
    const key = (name) =>
      act(() =>
        dom.reactProps(panel).onKeyDown({
          key: name,
          nativeEvent: { isComposing: false },
          target: listbox,
          preventDefault() {},
          stopPropagation() {},
        }),
      );
    assert.equal(active(), options[0].getAttribute("id"));
    await key("ArrowDown");
    assert.equal(active(), options[1].getAttribute("id"));
    await key("ArrowUp");
    assert.equal(active(), options[0].getAttribute("id"));
    await key("Escape");
    assert.equal(dom.document.activeElement, switcher);
    assert.equal(switcher.getAttribute("aria-expanded"), "false");
    await act(() => dom.reactProps(switcher).onClick());
    await act(() =>
      dom
        .reactProps(
          dom.findAll(
            dom.container,
            (el) => el.getAttribute?.("aria-label") === "Create Organization",
          )[0],
        )
        .onClick(),
    );
    const action = button(dom, "Extension DetailsNew");
    assert.ok(action);
    const pills = dom.findAll(dom.container, (el) =>
      el.getAttribute?.("class")?.startsWith("pill "),
    );
    assert.deepEqual(
      pills.map((el) => [el.textContent, el.getAttribute("class")]),
      [["New", "pill pill--neutral"]],
    );
    await act(() => dom.reactProps(action).onClick());
    assert.deepEqual(opened, ["create", "/example"]);
  } finally {
    await act(() => root.unmount());
  }
});

for (const shell of ["Settings", "Work"]) {
  test(`Workspace creation in ${shell} stays in its opening scope and navigates only after the pending lock releases`, (t) =>
    workspaceCreationIn(t, shell));
}

async function workspaceCreationIn(t, shell) {
  const dom = createTestDom();
  installBrowserShims(dom);
  const orgA = makeOrg(orgAId, "Atlas", "owner", [makeWs(ws1Id, "Studio")]);
  const ws2Id = "0194f320-2002-7000-8000-000000000000";
  const orgB = makeOrg(orgBId, "Beacon", "owner", [makeWs(ws2Id, "Office")]);
  const createdId = "0194f320-2003-7000-8000-000000000000";
  const page = shell === "Settings" ? "settings/general" : "channels";
  const pathA = `/${orgAId}/${ws1Id}/${page}`;
  const pathB = `/${orgBId}/${ws2Id}/${page}`;
  const session = makeSession([orgA, orgB]);
  const capabilities = { surfaces: [], notices: [] };
  const posted = Promise.withResolvers();
  const release = Promise.withResolvers();
  const { vite, root } = await lifecycleHarness(
    t,
    {
      HTMLElement: dom.HTMLElement,
      CSS: { supports: () => false },
      navigator: dom.window.navigator,
      FormData: class extends DomFormData {
        constructor(form) {
          super(dom, form);
        }
      },
      fetch: async (request) => {
        const path = new URL(request.url).pathname;
        if (path.endsWith("/auth/session")) return Response.json(session);
        if (request.method === "POST") {
          posted.resolve({ path, body: await request.json() });
          await release.promise;
          return Response.json(
            { organization_id: orgAId, workspace_id: createdId },
            { status: 201 },
          );
        }
        if (path.endsWith("/members")) return Response.json({ members: [] });
        return Response.json([]);
      },
    },
    { dom },
  );
  const { SettingsShell } = await vite.ssrLoadModule(
    "/src/shell/SettingsShell.tsx",
  );
  const { AppShell } = await vite.ssrLoadModule("/src/shell/AppShell.tsx");
  const { useLocalNavigation } = await vite.ssrLoadModule(
    "/src/shell/NavigationGuard.tsx",
  );
  const { queryClient, revalidateSession } = await vite.ssrLoadModule(
    "/src/api/session.ts",
  );
  await revalidateSession();
  function UnlockedWorkPage() {
    assert.equal(
      useLocalNavigation(),
      null,
      "discussion pages keep their existing navigation behavior",
    );
    return "Body";
  }
  function Host() {
    const { pathname } = useLocation();
    if (pathname !== pathA && pathname !== pathB) return "Created Workspace";
    const org = pathname === pathA ? orgA : orgB;
    const workspace = org.workspaces[0];
    if (shell === "Work") {
      return h(
        AppShell,
        {
          org,
          workspace,
          session,
          capabilities,
          section: "channels",
          tenancy: "multi_organization",
        },
        h(UnlockedWorkPage),
      );
    }
    return h(
      SettingsShell,
      {
        target: {
          scope: "workspace",
          page: "general",
          org,
          workspace,
        },
        tenancy: "multi_organization",
        session,
        capabilities,
        recent: ws1Id,
        dirty: false,
        locked: false,
      },
      () => "Body",
    );
  }
  const router = createMemoryRouter([{ path: "*", element: h(Host) }], {
    initialEntries: [pathB, pathA],
  });
  async function openCreate() {
    const picker = dom.findAll(dom.container, (el) =>
      el.getAttribute?.("aria-label")?.startsWith("Switch Workspace:"),
    )[0];
    await act(() => dom.reactProps(picker).onClick());
    const create = dom.findAll(
      dom.container,
      (el) => el.getAttribute?.("aria-label") === "Create Workspace",
    )[0];
    await act(() => dom.reactProps(create).onClick());
    return dialogs(dom)[0];
  }
  try {
    await act(() =>
      root.render(
        h(
          QueryClientProvider,
          { client: queryClient },
          h(RouterProvider, { router }),
        ),
      ),
    );
    await openCreate();
    await act(() => router.navigate(-1));
    assert.equal(router.state.location.pathname, pathB);
    assert.equal(
      dialogs(dom).length,
      0,
      "an open modal does not carry a draft to another Organization",
    );
    await act(() => router.navigate(1));
    const modal = await openCreate();
    const form = dom.findAll(modal, (el) => el.tagName === "FORM")[0];
    const name = dom.findAll(
      form,
      (el) => el.tagName === "INPUT" && el.name === "name",
    )[0];
    name.value = "Design Lab";
    await act(() =>
      dom
        .reactProps(form)
        .onSubmit({ currentTarget: form, preventDefault() {} }),
    );
    assert.deepEqual(await posted.promise, {
      path: `/api/browser/organizations/${orgAId}/workspaces`,
      body: { name: "Design Lab" },
    });
    assert.equal(
      dom.reactProps(button(dom, "Create Workspace", modal)).disabled,
      true,
    );
    await act(() => router.navigate(-1));
    assert.equal(
      router.state.location.pathname,
      pathA,
      "Back cannot leave a pending creation",
    );
    assert.equal(dialogs(dom).length, 1);
    await act(() => release.resolve());
    await waitFor(
      () => router.state.location.pathname === `/${orgAId}/${createdId}`,
      "created Workspace opens after unlock",
    );
    assert.equal(dialogs(dom).length, 0);
  } finally {
    release.resolve();
    await act(() => root.unmount());
    router.dispose();
    queryClient.clear();
  }
}

test("Organization General keeps the management action secondary and displays only nonempty accent prompts", async (t) => {
  const dom = createTestDom();
  const org = makeOrg(orgAId, "Atlas", "owner", []);
  const href = `/example/orgs/${orgAId}`;
  const navigation = {
    surface_id: "manage",
    scope: "organization",
    scope_id: orgAId,
    slot: "navigation",
    label: "Billing",
    href,
    badge: "New",
    badge_tone: "warning",
  };
  const caps = {
    surfaces: [navigation],
    organization_badges: [
      {
        organization_id: orgAId,
        label: "Free",
        action_label: "Billing",
        action_href: href,
      },
    ],
  };
  const { vite, root } = await lifecycleHarness(
    t,
    {
      HTMLElement: dom.HTMLElement,
      fetch: async () => Response.json(caps),
    },
    { dom },
  );
  const { OrganizationPlanRow } = await vite.ssrLoadModule(
    "/src/pages/OrganizationPlan.tsx",
  );
  const { queryClient } = await vite.ssrLoadModule("/src/api/session.ts");
  const pills = () =>
    dom
      .findAll(dom.container, (el) =>
        el.getAttribute?.("class")?.startsWith("pill "),
      )
      .map((el) => [el.textContent, el.getAttribute("class")]);
  const assertAction = () => {
    const action = button(dom, "Billing");
    assert.ok(action?.getAttribute("class")?.includes("button--secondary"));
  };
  try {
    await act(() =>
      root.render(
        h(
          QueryClientProvider,
          { client: queryClient },
          h(OrganizationPlanRow, { org }),
        ),
      ),
    );
    await waitFor(
      () => button(dom, "Billing"),
      "the plan management action is loaded",
    );
    assert.deepEqual(pills(), [["Free", "pill pill--neutral"]]);
    assertAction();
    await act(() =>
      queryClient.setQueriesData(
        { queryKey: accountKey("capabilities", "discovery") },
        {
          ...caps,
          surfaces: [
            navigation,
            {
              ...navigation,
              slot: "sidebar",
              badge_tone: "accent",
              badge: "  ",
            },
            {
              ...navigation,
              slot: "palette",
              badge_tone: "accent",
              badge: "  Explore options  ",
            },
          ],
        },
      ),
    );
    await waitFor(
      () => pills().length === 2,
      "the matching accent prompt is displayed",
    );
    assert.deepEqual(pills(), [
      ["Free", "pill pill--neutral"],
      ["Explore options", "pill pill--accent"],
    ]);
    assertAction();
  } finally {
    await act(() => root.unmount());
    queryClient.clear();
  }
});

test("Personal Settings retries the first Organization's default Workspace without creating it again", async (t) => {
  const dom = createTestDom();
  dom.HTMLElement.prototype.focus = function () {
    dom.document.activeElement = this;
  };
  installBrowserShims(dom);
  const org = makeOrg(orgAId, "Atlas", "owner", []);
  const workspace = makeWs(ws1Id, "Studio");
  const posts = [];
  let workspaceReadable = false;
  const { vite, root } = await lifecycleHarness(
    t,
    {
      HTMLElement: dom.HTMLElement,
      CSS: { supports: () => false },
      navigator: dom.window.navigator,
      FormData: class extends DomFormData {
        constructor(form) {
          super(dom, form);
        }
      },
      fetch: async (request) => {
        const path = new URL(request.url).pathname;
        if (
          path === "/api/browser/organizations" &&
          request.method === "POST"
        ) {
          posts.push(await request.json());
          return Response.json(
            { organization_id: orgAId, default_workspace_id: ws1Id },
            { status: 201 },
          );
        }
        if (path.endsWith("/auth/session")) {
          return Response.json(
            makeSession(
              posts.length
                ? [{ ...org, workspaces: workspaceReadable ? [workspace] : [] }]
                : [],
            ),
          );
        }
        return Response.json({});
      },
    },
    { dom },
  );
  const { SettingsShell } = await vite.ssrLoadModule(
    "/src/shell/SettingsShell.tsx",
  );
  const { queryClient, useSession, revalidateSession } =
    await vite.ssrLoadModule("/src/api/session.ts");
  const { resolveSettings } = await vite.ssrLoadModule("/src/routes.ts");
  const tenancy = "multi_organization";
  await revalidateSession();
  function Host() {
    const { pathname, search } = useLocation();
    const { data: session } = useSession();
    if (!session) return null;
    const settings = resolveSettings(
      pathname,
      search,
      tenancy,
      session.organizations,
    );
    if (!settings) return "Created Workspace";
    return h(
      SettingsShell,
      {
        target: settings.target,
        tenancy,
        session,
        capabilities: { surfaces: [] },
        recent: null,
        dirty: false,
        locked: false,
      },
      () => "Body",
    );
  }
  const router = createMemoryRouter([{ path: "*", element: h(Host) }], {
    initialEntries: ["/account"],
  });
  try {
    await act(() =>
      root.render(
        h(
          QueryClientProvider,
          { client: queryClient },
          h(RouterProvider, { router }),
        ),
      ),
    );
    const search = dom.findAll(
      dom.container,
      (el) => el.getAttribute?.("aria-label") === "Search",
    )[0];
    assert.ok(search);
    await act(() => dom.reactProps(search).onClick());
    assert.equal(
      dom.document.activeElement.getAttribute("aria-label"),
      "Search navigation",
    );
    const create = dom.findAll(
      dialogs(dom)[0],
      (el) =>
        el.getAttribute?.("role") === "option" &&
        el.textContent === "Create Organization",
    )[0];
    assert.ok(create);
    await act(() => dom.reactProps(create).onClick());
    const modal = dialogs(dom)[0];
    const form = dom.findAll(modal, (el) => el.tagName === "FORM")[0];
    const name = dom.findAll(
      form,
      (el) => el.tagName === "INPUT" && el.name === "organization_name",
    )[0];
    name.value = "Atlas";
    const submit = () =>
      act(() =>
        dom
          .reactProps(form)
          .onSubmit({ currentTarget: form, preventDefault() {} }),
      );
    await submit();
    await waitFor(
      () =>
        dom.container.textContent.includes("Your Organization was created.") &&
        dom.findAll(
          dom.container,
          (el) =>
            el.getAttribute?.("aria-label") === "Switch Organization: Atlas",
        ).length > 0,
      "the created Organization becomes the default and the dialog retains its receipt",
    );
    assert.equal(router.state.location.pathname, "/account");
    assert.equal(dialogs(dom)[0], modal);
    assert.equal(button(dom, "Open Workspace", modal).disabled, false);
    workspaceReadable = true;
    await submit();
    await waitFor(
      () => router.state.location.pathname === `/${orgAId}/${ws1Id}/boards`,
      "the retry opens the committed Workspace",
    );
    assert.deepEqual(posts, [{ name: "Atlas" }]);
    assert.equal(dialogs(dom).length, 0);
  } finally {
    await act(() => root.unmount());
    router.dispose();
    queryClient.clear();
  }
});

test("Organization & Workspace usage render real metrics without fake zeros, avoid double-counting reserved bytes, and guard quota & LoopGuard edits", async (t) => {
  const dom = createTestDom();
  installBrowserShims(dom);
  const orgA = makeOrg(orgAId, "Alpha Team", "owner", [
    makeWs(ws1Id, "Studio", "admin"),
  ]);
  const orgB = makeOrg(orgBId, "Bravo Labs", "owner", []);
  let activeSession = {
    ...makeSession([orgA, orgB]),
    capabilities: {
      surfaces: [
        {
          surface_id: "management",
          scope: "organization",
          scope_id: orgAId,
          slot: "navigation",
          label: "Organization limits",
          href: `/example/orgs/${orgAId}`,
        },
      ],
    },
  };

  let orgUsageGate = Promise.withResolvers();
  let orgUsageFail = false;
  let orgDefaultQuotaBytes = 512 * 1024 * 1024;
  let wsUsageGate = Promise.withResolvers();
  let defaultQuotaMode = "fail"; // "fail" -> 500, "hold" -> pending promise
  let defaultQuotaHold = null;
  let guardPutMode = "conflict"; // "conflict" -> 409, "fail" -> 500, "hold-body" -> delay Response.text(), "ok" -> 200 JSON
  let guardBodyStarted = null;
  let guardBodyHold = null;
  let guardGetFail = false;
  let guardGetStarted = null;
  let guardGetHold = null;
  let guardGetSignal = null;
  let guardGetCount = 0;
  let wsGuardGetCount = 0;
  let serverGuard = { warning: 15, hard_stop: 30 };
  let wsServerGuard = { warning: 10, hard_stop: 20 };
  const memberQuotaPuts = [];
  const externalAssignments = [];

  const fireBeforeUnload = () =>
    !dom.window.dispatchEvent({ type: "beforeunload", cancelable: true });

  class BoundFormData extends DomFormData {
    constructor(form) {
      super(dom, form);
    }
  }

  const { vite, root } = await lifecycleHarness(
    t,
    {
      FormData: BoundFormData,
      HTMLElement: dom.HTMLElement,
      CSS: { supports: () => false },
      navigator: dom.window.navigator,
      location: {
        origin: "https://owlspace.test",
        assign: (href) => {
          externalAssignments.push({
            href,
            beforeUnloadPrevented: fireBeforeUnload(),
          });
        },
        replace: (href) => {
          externalAssignments.push({
            href,
            beforeUnloadPrevented: fireBeforeUnload(),
          });
        },
      },
      fetch: async (request) => {
        const path = new URL(request.url).pathname;
        if (path.endsWith("/auth/session")) return Response.json(activeSession);
        if (path.endsWith(`/organizations/${orgAId}/usage`)) {
          if (orgUsageGate) await orgUsageGate.promise;
          if (orgUsageFail) {
            return Response.json(
              { message: "Usage temporarily unavailable" },
              { status: 500 },
            );
          }
          const usage = makeOrgUsage();
          usage.space_file_drives.default_personal_file_quota_bytes =
            orgDefaultQuotaBytes;
          return Response.json(usage);
        }
        if (path.endsWith(`/organizations/${orgBId}/usage`)) {
          return Response.json(
            makeOrgUsage({
              seats: { used: 1, limit: 3 },
              manage_url: "https://evil.example/phish",
            }),
          );
        }
        if (path.endsWith(`/workspaces/${ws1Id}/usage`)) {
          if (wsUsageGate) await wsUsageGate.promise;
          return Response.json(makeWorkspaceUsage());
        }
        if (path.endsWith("/members")) {
          return Response.json([
            {
              account_id: member2Id,
              display_name: "Sam Rivera",
              avatar_url: null,
              role: "member",
            },
          ]);
        }
        if (path.endsWith("/personal-file-quota") && request.method === "PUT") {
          memberQuotaPuts.push(await request.json());
          return new Response(null, { status: 204 });
        }
        if (
          path.endsWith("/file-quotas/default-personal") &&
          request.method === "PUT"
        ) {
          if (defaultQuotaMode === "hold" && defaultQuotaHold)
            await defaultQuotaHold.promise;
          if (defaultQuotaMode === "fail") {
            return Response.json(
              { message: "Quota service unavailable" },
              { status: 500 },
            );
          }
          return new Response(null, { status: 204 });
        }
        if (path.endsWith("/loop-guard-policy")) {
          const isWs = path.includes(`/workspaces/${ws1Id}/`);
          if (request.method === "GET") {
            if (isWs) {
              wsGuardGetCount += 1;
              return Response.json(wsServerGuard);
            }
            guardGetCount += 1;
            const snapshot = { ...serverGuard };
            if (guardGetHold) {
              const started = guardGetStarted;
              const hold = guardGetHold;
              guardGetStarted = null;
              guardGetHold = null;
              guardGetSignal = request.signal;
              started?.resolve();
              await hold.promise;
            }
            if (guardGetFail) {
              return Response.json(
                { message: "Loop guard read unavailable" },
                { status: 500 },
              );
            }
            return Response.json(snapshot);
          }
          if (request.method === "PUT") {
            const payload = await request.json();
            if (isWs) {
              wsServerGuard = payload.policy;
              return Response.json(wsServerGuard);
            }
            if (guardPutMode === "hold-body" && guardBodyHold) {
              const started = guardBodyStarted;
              const hold = guardBodyHold;
              guardBodyStarted = null;
              guardBodyHold = null;
              const res = new Response(null, {
                status: 200,
                headers: { "content-type": "application/json" },
              });
              res.text = async () => {
                started?.resolve();
                await hold.promise;
                return JSON.stringify(payload.policy);
              };
              return res;
            }
            if (guardPutMode === "fail") {
              return Response.json(
                { message: "Loop guard write failed" },
                { status: 500 },
              );
            }
            if (guardPutMode === "conflict") {
              serverGuard = { warning: 20, hard_stop: 40 };
              return Response.json(
                { code: "conflict", current: serverGuard },
                { status: 409 },
              );
            }
            serverGuard = payload.policy;
            return Response.json(serverGuard);
          }
        }
        return Response.json({});
      },
    },
    { dom },
  );

  const { api, queryClient, required, revalidateSession } =
    await vite.ssrLoadModule("/src/api/session.ts");
  await revalidateSession();
  const { OrganizationResourceUsage } = await vite.ssrLoadModule(
    "/src/pages/files/OrganizationResourceUsage.tsx",
  );
  const { OrganizationStorageQuotas } = await vite.ssrLoadModule(
    "/src/pages/files/OrganizationStorageQuotas.tsx",
  );
  const { WorkspaceUsageSummary } = await vite.ssrLoadModule(
    "/src/pages/files/WorkspaceUsageSummary.tsx",
  );
  const { GuardPolicy } = await vite.ssrLoadModule(
    "/src/components/LoopGuard.tsx",
  );
  const { NavigationGuard, useShellGuard } = await vite.ssrLoadModule(
    "/src/shell/NavigationGuard.tsx",
  );

  let setView;
  function Host() {
    const [view, updateView] = useState({
      org: orgA,
      editable: true,
      mode: "org",
    });
    setView = updateView;
    const guard = useShellGuard(false);
    return h(
      NavigationGuard,
      { guard },
      view.mode === "org"
        ? h(
            "div",
            null,
            h(OrganizationResourceUsage, { org: view.org }),
            h(OrganizationStorageQuotas, {
              org: view.org,
              editable: view.editable,
            }),
            h(GuardPolicy, {
              scope: { org: view.org.organization_id },
              editable: view.editable,
            }),
          )
        : view.mode === "workspace"
          ? h(
              "div",
              null,
              h(WorkspaceUsageSummary, {
                scope: { org: orgAId, workspace: ws1Id },
              }),
              h(GuardPolicy, {
                scope: { org: orgAId, workspace: ws1Id },
                editable: view.editable,
              }),
            )
          : h("div", null, "Signed out"),
    );
  }

  const router = createMemoryRouter(
    [
      { path: "/limits", element: h(Host) },
      { path: "/other", element: h("div", null, "Other") },
    ],
    { initialEntries: ["/limits"] },
  );

  try {
    await act(() =>
      root.render(
        h(
          QueryClientProvider,
          { client: queryClient },
          h(RouterProvider, { router }),
        ),
      ),
    );
    // While usage is loading, NEVER show fake 0 / 0 B metrics in any metric value cell!
    for (const cell of dom.findAll(dom.container, (el) =>
      el.className?.includes("storage-metric-value"),
    )) {
      assert.equal(
        cell.textContent.trim(),
        "",
        "loading metric cell must be skeleton only",
      );
    }

    // Resolve Org A usage -> check complete metrics & exact non-double-counted pool headline:
    // pool.used (100 MiB) + external (50 MiB) = 150 MiB / 1 GiB, with 20 MiB reserved separately (NOT 170 MiB).
    orgUsageGate.resolve();
    orgUsageGate = null;
    await waitFor(
      () => dom.container.textContent.includes("4 / 10"),
      "org resource usage populated",
    );
    assert.match(dom.container.textContent, /4 \/ 10/); // seats
    assert.match(dom.container.textContent, /2 \/ 5/); // workspaces
    assert.match(dom.container.textContent, /3 · Unlimited/); // machines
    assert.match(dom.container.textContent, /6 \/ 20/); // agents
    assert.match(dom.container.textContent, /3 schedules · 5 event triggers/);
    // Chat files show caller-visible usage + caller-owned staging reservation, with per-pool limit in hint
    // and NO combined used+reserved/limit fraction or progress meter.
    assert.match(
      dom.container.textContent,
      /12 MiB visible · 4 MiB my uploads/,
    );
    assert.match(
      dom.container.textContent,
      /Org live\/staging pool limit 512 MiB each/,
    );
    assert.doesNotMatch(dom.container.textContent, /12 MiB \/ 512 MiB|16 MiB/);
    assert.equal(
      dom.findAll(dom.container, (el) => el.tagName === "PROGRESS").length,
      1,
      "only Space Files pool renders a progress bar, never Chat files",
    );
    assert.match(dom.container.textContent, /Replay 30d · Audit 90d/);
    assert.match(dom.container.textContent, /150 MiB \/ 1 GiB/);
    assert.doesNotMatch(dom.container.textContent, /170 MiB/);
    assert.match(dom.container.textContent, /20 MiB reserved/);
    assert.ok(
      button(dom, "Manage limits"),
      "authorized Organization manage_url button shown",
    );

    // 1. Default personal quota edit: guards leave & Manage limits (openExternal skips second beforeunload),
    // preserves draft on Cancel & 500 error, locks while pending.
    const quotaInput = () =>
      dom.findAll(
        dom.container,
        (el) =>
          el.tagName === "INPUT" &&
          (el.name === "default_personal_quota" ||
            el.getAttribute("name") === "default_personal_quota"),
      )[0];
    await act(async () => {
      dom
        .reactProps(quotaInput())
        .onChange({ currentTarget: { value: "256" } });
    });
    await flush(2);
    // Unapproved beforeunload stays protected while dirty!
    assert.equal(
      fireBeforeUnload(),
      true,
      "unapproved beforeunload is guarded",
    );
    // Manage limits while dirty prompts once; Cancel preserves draft and keeps beforeunload guarded.
    await act(async () => {
      dom.reactProps(button(dom, "Manage limits")).onClick();
    });
    await waitFor(() => dialogs(dom).length === 1, "Manage limits confirm");
    await act(async () => {
      dom.reactProps(button(dom, "Cancel", dialogs(dom)[0])).onClick();
    });
    assert.equal(externalAssignments.length, 0);
    assert.equal(quotaInput().value, "256", "Cancel preserves quota draft");
    assert.equal(
      fireBeforeUnload(),
      true,
      "beforeunload stays guarded after Cancel",
    );
    // Confirming Manage limits approves unload (openExternal) so beforeunload is NOT triggered a second time!
    await act(async () => {
      dom.reactProps(button(dom, "Manage limits")).onClick();
    });
    await waitFor(() => dialogs(dom).length === 1, "Manage limits confirm 2");
    await act(async () => {
      dom.reactProps(button(dom, "Discard changes", dialogs(dom)[0])).onClick();
    });
    assert.deepEqual(externalAssignments, [
      {
        href: `https://owlspace.test/example/orgs/${orgAId}`,
        beforeUnloadPrevented: false,
      },
    ]);

    // Submit failure (500) preserves draft!
    const quotaForm = dom.findAll(
      dom.container,
      (el) =>
        el.tagName === "FORM" &&
        dom.findAll(el, (c) => c === quotaInput()).length > 0,
    )[0];
    await act(async () => {
      dom.reactProps(quotaForm).onSubmit({ preventDefault() {} });
    });
    await waitFor(
      () =>
        dom.findAll(dom.container, (el) => el.getAttribute("role") === "alert")
          .length > 0,
      "quota 500 error",
    );
    assert.equal(
      quotaInput().value,
      "256",
      "failed quota save preserves draft",
    );

    // Pending submit locks navigation without opening discard dialog.
    defaultQuotaMode = "hold";
    defaultQuotaHold = Promise.withResolvers();
    await act(async () => {
      dom.reactProps(quotaForm).onSubmit({ preventDefault() {} });
    });
    await act(async () => {
      void router.navigate("/other");
    });
    assert.equal(router.state.location.pathname, "/limits");
    assert.equal(
      dialogs(dom).length,
      0,
      "pending save locks without discard prompt",
    );
    // Successful PUT (204) followed by failing GET /usage (500) keeps confirmed 256 MiB in input & Current policy!
    orgUsageFail = true;
    defaultQuotaMode = "ok";
    defaultQuotaHold.resolve();
    await waitFor(
      () =>
        !button(dom, "Cancel") &&
        dom.container.textContent.includes("Current policy: 256 MiB"),
      "quota saved & retains 256 MiB despite refresh 500",
    );
    assert.equal(
      quotaInput().value,
      "256",
      "input keeps confirmed 256 MiB when post-save /usage GET fails",
    );
    assert.doesNotMatch(
      dom.container.textContent,
      /Current policy: 512 MiB/,
      "Current policy must not snap back to stale 512 MiB",
    );
    // Subsequent authoritative /usage GET (200) updates both Current policy and input.
    orgUsageFail = false;
    orgDefaultQuotaBytes = 384 * 1024 * 1024;
    await act(async () => {
      dom.reactProps(button(dom, "Refresh usage")).onClick();
    });
    await waitFor(
      () => dom.container.textContent.includes("Current policy: 384 MiB"),
      "authoritative refresh updates default quota to 384 MiB",
    );
    assert.equal(quotaInput().value, "384");

    // 2. MemberQuotaDialog: confirmDiscard blocks implicit Enter/form submit (0 PUTs),
    // Cancel preserves draft, explicit Save issues 1 PUT, and Org A -> Org B clears open dialog.
    await act(async () => {
      dom.reactProps(button(dom, "Set quota")).onClick();
    });
    await waitFor(() => dialogs(dom).length === 1, "member quota dialog");
    const memberInput = () =>
      dom.findAll(
        dialogs(dom)[0],
        (el) =>
          el.tagName === "INPUT" &&
          (el.name === "member_personal_quota" ||
            el.getAttribute("name") === "member_personal_quota"),
      )[0];
    await act(async () => {
      dom
        .reactProps(memberInput())
        .onChange({ currentTarget: { value: "64" } });
    });
    // Enter confirmDiscard state via Esc/Cancel.
    await act(async () => {
      dom.reactProps(button(dom, "Cancel", dialogs(dom)[0])).onClick();
    });
    assert.match(
      dialogs(dom)[0].textContent,
      /This will discard your unsaved changes/,
    );
    // Implicit Enter submit on the form while confirmDiscard is open MUST issue 0 PUTs!
    const memberForm = () =>
      dom.findAll(dialogs(dom)[0], (el) => el.tagName === "FORM")[0];
    await act(async () => {
      dom.reactProps(memberForm()).onSubmit({ preventDefault() {} });
    });
    assert.equal(
      memberQuotaPuts.length,
      0,
      "submitting form during discard confirmation must not write",
    );
    assert.equal(dialogs(dom).length, 1);
    // Cancel discard confirmation preserves draft "64", then explicit Save writes once!
    await act(async () => {
      dom.reactProps(button(dom, "Cancel", dialogs(dom)[0])).onClick();
    });
    assert.equal(memberInput().value, "64");
    orgUsageFail = true;
    await act(async () => {
      dom.reactProps(memberForm()).onSubmit({ preventDefault() {} });
    });
    await waitFor(
      () => memberQuotaPuts.length === 1 && dialogs(dom).length === 0,
      "explicit member quota save committed once",
    );
    assert.deepEqual(memberQuotaPuts, [{ quota_bytes: 64 * 1024 * 1024 }]);
    assert.match(
      dom.container.textContent,
      /Sam Rivera.*64 MiB/s,
      "member row retains confirmed 64 MiB when post-save /usage GET fails",
    );
    orgUsageFail = false;

    // Re-open dialog and switch to Org B -> clears Org A's open dialog & foreign manage_url is hidden!
    await act(async () => {
      dom.reactProps(button(dom, "Set quota")).onClick();
    });
    await waitFor(() => dialogs(dom).length === 1, "reopened member dialog");
    await act(async () => {
      setView({ org: orgB, editable: true, mode: "org" });
    });
    await waitFor(
      () =>
        dialogs(dom).length === 0 &&
        dom.container.textContent.includes("1 / 3"),
      "switched to Org B with zero residual dialog",
    );
    assert.equal(
      button(dom, "Manage limits"),
      undefined,
      "foreign manage_url must not render button",
    );

    // 3. LoopGuard: dirty edit guards navigation, 409 conflict preserves draft, access loss clears without blocking.
    await act(async () => {
      setView({ org: orgA, editable: true, mode: "org" });
    });
    await waitFor(
      () => dom.container.textContent.includes("Save run limits"),
      "LoopGuard loaded",
    );
    const warningInput = () =>
      dom.findAll(
        dom.container,
        (el) =>
          el.tagName === "INPUT" &&
          (el.name === "warning" || el.getAttribute("name") === "warning"),
      )[0];
    await act(async () => {
      dom
        .reactProps(warningInput())
        .onChange({ target: { value: "25" }, currentTarget: { value: "25" } });
    });
    await act(async () => {
      void router.navigate("/other");
    });
    await waitFor(() => dialogs(dom).length === 1, "LoopGuard nav guard");
    await act(async () => {
      dom.reactProps(button(dom, "Cancel", dialogs(dom)[0])).onClick();
    });
    assert.equal(
      warningInput().value,
      "25",
      "Cancel preserves LoopGuard draft",
    );

    // 409 conflict preserves draft and shows server values.
    const guardForm = dom.findAll(
      dom.container,
      (el) =>
        el.tagName === "FORM" &&
        dom.findAll(el, (c) => c === warningInput()).length > 0,
    )[0];
    await act(async () => {
      dom.reactProps(guardForm).onSubmit({
        preventDefault() {},
        currentTarget: guardForm,
      });
    });
    await waitFor(
      () => dom.container.textContent.includes("Retry changes"),
      "LoopGuard 409 conflict",
    );
    assert.equal(warningInput().value, "25", "409 conflict preserves draft");

    // Rebase after 409; write failure (500) preserves draft; then 200 OK JSON updates cache without immediate GET.
    await act(async () => {
      dom.reactProps(button(dom, "Retry changes")).onClick();
    });
    guardPutMode = "fail";
    await act(async () => {
      dom.reactProps(guardForm).onSubmit({
        preventDefault() {},
        currentTarget: guardForm,
      });
    });
    await waitFor(
      () =>
        dom
          .findAll(dom.container, (el) => el.getAttribute("role") === "alert")
          .some((el) => el.textContent.includes("Try again")),
      "LoopGuard 500 write failure",
    );
    assert.equal(warningInput().value, "25", "500 write error preserves draft");

    // Seed dependent board/channel queries (same org, second workspace, and another org) to verify scoped invalidation.
    const ws2Id = "0194f320-2002-7000-8000-000000000000";
    const depKeys = {
      ws1Boards: workspaceKey(
        { org: orgAId, workspace: ws1Id },
        "boards",
        "list",
      ),
      ws1BoardSettings: workspaceKey(
        { org: orgAId, workspace: ws1Id },
        "board",
        "settings",
        { boardId: "b1" },
      ),
      ws1BoardColumns: workspaceKey(
        { org: orgAId, workspace: ws1Id },
        "board",
        "columns",
        { boardId: "b1" },
      ),
      ws1BoardCards: workspaceKey(
        { org: orgAId, workspace: ws1Id },
        "board",
        "cards",
        { boardId: "b1", filter: {} },
      ),
      ws1Channels: workspaceKey(
        { org: orgAId, workspace: ws1Id },
        "channels",
        "list",
      ),
      ws1ChannelDetail: workspaceKey(
        { org: orgAId, workspace: ws1Id },
        "channels",
        "detail",
        { ownerId: "c1" },
      ),
      ws1ChannelHistory: workspaceKey(
        { org: orgAId, workspace: ws1Id },
        "channels",
        "history",
        { ownerId: "c1", generation: 0, mode: "tail" },
      ),
      ws2BoardSettings: workspaceKey(
        { org: orgAId, workspace: ws2Id },
        "board",
        "settings",
        { boardId: "b2" },
      ),
      orgBBoards: workspaceKey(
        { org: orgBId, workspace: "ws-b" },
        "boards",
        "list",
      ),
      orgBBoardSettings: workspaceKey(
        { org: orgBId, workspace: "ws-b" },
        "board",
        "settings",
        { boardId: "b-other" },
      ),
      orgBChannelDetail: workspaceKey(
        { org: orgBId, workspace: "ws-b" },
        "channels",
        "detail",
        { ownerId: "c-other" },
      ),
    };
    const seedDepQueries = () => {
      for (const key of Object.values(depKeys)) {
        queryClient.setQueryData(key, { seeded: true });
      }
    };
    seedDepQueries();

    // Start a slow background GET holding stale 20/40 before submitting PUT 25/40:
    // successful PUT must cancel the stale GET before writing 25/40 so the delayed 20/40 cannot overwrite cache.
    guardGetStarted = Promise.withResolvers();
    guardGetHold = Promise.withResolvers();
    const staleGetStarted = guardGetStarted.promise;
    const staleGetHold = guardGetHold;
    void queryClient.invalidateQueries({
      queryKey: orgKey(orgAId, "organization-guard", "policy"),
    });
    await staleGetStarted;
    const guardGetsBeforeSave = guardGetCount;

    guardPutMode = "ok";
    await act(async () => {
      dom.reactProps(guardForm).onSubmit({
        preventDefault() {},
        currentTarget: guardForm,
      });
    });
    await waitFor(
      () =>
        !button(dom, "Cancel") &&
        dom.container.textContent.includes("Effective: 25 · Organization"),
      "LoopGuard saved from PUT JSON response",
    );
    assert.equal(
      guardGetCount,
      guardGetsBeforeSave,
      "successful LoopGuard PUT uses response JSON without an immediate refetch",
    );
    // Release the delayed stale 20/40 GET after 25/40 is displayed; cache and input must stay at 25/40.
    staleGetHold.resolve();
    await flush(4);
    assert.deepEqual(
      queryClient.getQueryData(orgKey(orgAId, "organization-guard", "policy")),
      {
        warning: 25,
        hard_stop: 30,
      },
    );
    assert.equal(warningInput().value, "25");

    // Org LoopGuard save invalidates inherited boards/board-settings/channels across orgA only, not columns/cards/history or orgB.
    assert.equal(
      queryClient.getQueryState(depKeys.ws1Boards)?.isInvalidated,
      true,
    );
    assert.equal(
      queryClient.getQueryState(depKeys.ws1BoardSettings)?.isInvalidated,
      true,
    );
    assert.equal(
      queryClient.getQueryState(depKeys.ws1Channels)?.isInvalidated,
      true,
    );
    assert.equal(
      queryClient.getQueryState(depKeys.ws1ChannelDetail)?.isInvalidated,
      true,
    );
    assert.equal(
      queryClient.getQueryState(depKeys.ws2BoardSettings)?.isInvalidated,
      true,
    );
    assert.equal(
      queryClient.getQueryState(depKeys.ws1BoardColumns)?.isInvalidated,
      false,
    );
    assert.equal(
      queryClient.getQueryState(depKeys.ws1BoardCards)?.isInvalidated,
      false,
    );
    assert.equal(
      queryClient.getQueryState(depKeys.ws1ChannelHistory)?.isInvalidated,
      false,
    );
    assert.equal(
      queryClient.getQueryState(depKeys.orgBBoards)?.isInvalidated,
      false,
    );
    assert.equal(
      queryClient.getQueryState(depKeys.orgBBoardSettings)?.isInvalidated,
      false,
    );
    assert.equal(
      queryClient.getQueryState(depKeys.orgBChannelDetail)?.isInvalidated,
      false,
    );

    // A later failing GET /loop-guard-policy (500) retains confirmed 25, then a healthy GET (200) updates to 35.
    guardGetFail = true;
    await act(async () => {
      await queryClient.invalidateQueries({
        queryKey: orgKey(orgAId, "organization-guard", "policy"),
      });
    });
    assert.equal(guardGetCount, guardGetsBeforeSave + 1);
    assert.equal(
      warningInput().value,
      "25",
      "failed post-save LoopGuard GET keeps confirmed saved policy",
    );
    guardGetFail = false;
    serverGuard = { warning: 35, hard_stop: 50 };
    await act(async () => {
      await queryClient.invalidateQueries({
        queryKey: orgKey(orgAId, "organization-guard", "policy"),
      });
    });
    await waitFor(
      () => dom.container.textContent.includes("Effective: 35 · Organization"),
      "subsequent authoritative LoopGuard GET updates cache",
    );
    assert.equal(warningInput().value, "35");

    // Access loss (editable -> false) clears dirty draft & releases guard without blocking.
    await act(async () => {
      dom
        .reactProps(warningInput())
        .onChange({ target: { value: "42" }, currentTarget: { value: "42" } });
    });
    await act(async () => {
      setView({ org: orgA, editable: false, mode: "org" });
    });
    await act(async () => {
      await router.navigate("/other");
    });
    assert.equal(router.state.location.pathname, "/other");
    await act(async () => {
      await router.navigate("/limits");
    });
    await waitFor(
      () => dom.container.textContent.includes("Organization usage & limits"),
      "returned to /limits",
    );

    // 4. WorkspaceUsageSummary: no fake 0 while pending, renders complete workspace metrics when loaded.
    await act(async () => {
      setView({ org: orgA, editable: true, mode: "workspace" });
    });
    await waitFor(
      () => dom.container.textContent.includes("Workspace usage & limits"),
      "WorkspaceUsageSummary mounted",
    );
    for (const cell of dom.findAll(dom.container, (el) =>
      el.className?.includes("storage-metric-value"),
    )) {
      assert.equal(
        cell.textContent.trim(),
        "",
        "workspace loading metric cell must be skeleton only",
      );
    }
    wsUsageGate.resolve();
    wsUsageGate = null;
    await waitFor(
      () => dom.container.textContent.includes("2 / 10"),
      "workspace usage populated",
    );
    assert.match(dom.container.textContent, /50 MiB \/ 512 MiB/);
    assert.match(dom.container.textContent, /10 MiB reserved/);
    assert.match(dom.container.textContent, /8 MiB visible · 4 MiB my uploads/);
    assert.match(
      dom.container.textContent,
      /Org live\/staging pool limit 512 MiB each/,
    );
    assert.equal(
      dom.findAll(dom.container, (el) => el.tagName === "PROGRESS").length,
      1,
      "workspace summary renders progress bar only for Space Files, not Chat files",
    );
    assert.match(dom.container.textContent, /2 machines · 4 agents/);
    assert.match(dom.container.textContent, /2 \/ 10/);
    assert.match(dom.container.textContent, /Minimum interval: 5m/);
    assert.match(dom.container.textContent, /3 \/ 15/);
    assert.match(dom.container.textContent, /Automation runs 14d · Replay 30d/);

    // Workspace LoopGuard save updates ws1 cache with zero extra GET and invalidates ws1 board settings & channels only.
    await waitFor(
      () => dom.container.textContent.includes("Effective: 10 · Workspace"),
      "workspace LoopGuard loaded",
    );
    seedDepQueries();
    const wsGuardGetsBefore = wsGuardGetCount;
    await act(async () => {
      dom
        .reactProps(warningInput())
        .onChange({ target: { value: "18" }, currentTarget: { value: "18" } });
    });
    const wsGuardForm = dom.findAll(
      dom.container,
      (el) =>
        el.tagName === "FORM" &&
        dom.findAll(el, (c) => c === warningInput()).length > 0,
    )[0];
    await act(async () => {
      dom.reactProps(wsGuardForm).onSubmit({
        preventDefault() {},
        currentTarget: wsGuardForm,
      });
    });
    await waitFor(
      () => dom.container.textContent.includes("Effective: 18 · Workspace"),
      "workspace LoopGuard saved from PUT JSON",
    );
    assert.equal(wsGuardGetCount, wsGuardGetsBefore);
    assert.equal(
      queryClient.getQueryState(depKeys.ws1Boards)?.isInvalidated,
      true,
    );
    assert.equal(
      queryClient.getQueryState(depKeys.ws1BoardSettings)?.isInvalidated,
      true,
    );
    assert.equal(
      queryClient.getQueryState(depKeys.ws1Channels)?.isInvalidated,
      true,
    );
    assert.equal(
      queryClient.getQueryState(depKeys.ws1ChannelDetail)?.isInvalidated,
      true,
    );
    assert.equal(
      queryClient.getQueryState(depKeys.ws1BoardColumns)?.isInvalidated,
      false,
    );
    assert.equal(
      queryClient.getQueryState(depKeys.ws1BoardCards)?.isInvalidated,
      false,
    );
    assert.equal(
      queryClient.getQueryState(depKeys.ws1ChannelHistory)?.isInvalidated,
      false,
    );
    assert.equal(
      queryClient.getQueryState(depKeys.ws2BoardSettings)?.isInvalidated,
      false,
    );
    assert.equal(
      queryClient.getQueryState(depKeys.orgBBoardSettings)?.isInvalidated,
      false,
    );

    // 5. Delayed PUT Response.text() body parse after onResponse + account switch to another account that can also read orgA:
    // late body (55) must neither cancel Account 2's active GET nor overwrite Account 2's loaded cache (14),
    // and evicted organization-usage must not be recreated.
    await act(async () => {
      setView({ org: orgA, editable: true, mode: "org" });
    });
    await waitFor(
      () =>
        dom.container.textContent.includes("Save run limits") && !!quotaInput(),
      "returned to org view for post-onResponse account switch check",
    );
    await act(async () => {
      dom
        .reactProps(quotaInput())
        .onChange({ currentTarget: { value: "128" } });
      dom
        .reactProps(warningInput())
        .onChange({ target: { value: "55" }, currentTarget: { value: "55" } });
    });
    defaultQuotaMode = "hold";
    defaultQuotaHold = Promise.withResolvers();
    guardPutMode = "hold-body";
    guardBodyStarted = Promise.withResolvers();
    guardBodyHold = Promise.withResolvers();
    const bodyStarted = guardBodyStarted.promise;
    const bodyHold = guardBodyHold;
    const quotaForm2 = dom.findAll(
      dom.container,
      (el) =>
        el.tagName === "FORM" &&
        dom.findAll(el, (c) => c === quotaInput()).length > 0,
    )[0];
    const guardForm2 = dom.findAll(
      dom.container,
      (el) =>
        el.tagName === "FORM" &&
        dom.findAll(el, (c) => c === warningInput()).length > 0,
    )[0];
    await act(async () => {
      dom.reactProps(quotaForm2).onSubmit({ preventDefault() {} });
      dom.reactProps(guardForm2).onSubmit({
        preventDefault() {},
        currentTarget: guardForm2,
      });
    });
    // Wait until PUT 200 headers passed onResponse and openapi-fetch entered response.text().
    await bodyStarted;

    // Switch to Account 2 (different account_id/csrf_token) who can ALSO read orgA, where orgA policy is warning=14.
    activeSession = {
      ...makeSession([orgA, orgB]),
      account_id: member2Id,
      display_name: "Sam Rivera",
      email: "sam@example.test",
      csrf_token: "csrf-account-2",
    };
    serverGuard = { warning: 14, hard_stop: 30 };
    await act(async () => {
      setView({ org: orgA, editable: true, mode: "signed-out" });
      await revalidateSession();
    });
    // Account 2 loads orgKey(orgAId, "organization-guard", "policy") as warning=14, then starts a refresh GET on the same key.
    await queryClient.fetchQuery({
      queryKey: orgKey(orgAId, "organization-guard", "policy"),
      queryFn: async () => ({ warning: 14, hard_stop: 30 }),
    });
    guardGetStarted = Promise.withResolvers();
    guardGetHold = Promise.withResolvers();
    const acct2GetStarted = guardGetStarted.promise;
    const acct2GetHold = guardGetHold;
    const acct2Refresh = queryClient.fetchQuery({
      queryKey: orgKey(orgAId, "organization-guard", "policy"),
      staleTime: 0,
      queryFn: async ({ signal }) =>
        required(
          await api.GET("/api/browser/organizations/{org}/loop-guard-policy", {
            params: { path: { org: orgAId } },
            signal,
          }),
        ),
    });
    await acct2GetStarted;
    const acct2Signal = guardGetSignal;

    // Release Account 1's delayed PUT body (warning=55) and held default-quota PUT.
    defaultQuotaMode = "ok";
    defaultQuotaHold.resolve();
    bodyHold.resolve();
    await flush(6);
    assert.equal(
      acct2Signal?.aborted,
      false,
      "Account 1's late PUT body must not cancel Account 2's in-flight GET",
    );
    assert.deepEqual(
      queryClient.getQueryData(orgKey(orgAId, "organization-guard", "policy")),
      { warning: 14, hard_stop: 30 },
      "Account 1's late PUT body (55) must not overwrite Account 2's cache (14)",
    );
    assert.equal(
      queryClient.getQueryData(orgKey(orgAId, "organization-usage", "usage")),
      undefined,
      "Account 1's late default-quota PUT must not recreate evicted organization-usage cache",
    );
    acct2GetHold.resolve();
    await acct2Refresh;
  } finally {
    await queryClient.cancelQueries();
    await flush(2);
    await act(() => root.unmount());
    router.dispose();
    queryClient.clear();
  }
});

test("ConnectorEditor Composio missing-key tab eliminates dead ends: Org Admin gets direct org setup, non-admin points to admin", async (t) => {
  const dom = createTestDom();
  installBrowserShims(dom);
  const ws = makeWs(ws1Id, "Studio", "admin");
  const adminOrg = makeOrg(orgAId, "Alpha Team", "owner", [ws]);
  const memberOrg = makeOrg(orgAId, "Alpha Team", "member", [ws]);

  const { vite, root } = await lifecycleHarness(
    t,
    {
      HTMLElement: dom.HTMLElement,
      CSS: { supports: () => false },
      navigator: dom.window.navigator,
      fetch: async (request) => {
        const path = new URL(request.url).pathname;
        if (path.endsWith("/auth/session"))
          return Response.json(makeSession([adminOrg]));
        if (path.endsWith("/connectors"))
          return Response.json({ connectors: [] });
        if (path.endsWith("/composio/config"))
          return Response.json({
            configured: false,
            configuration_revision: null,
          });
        if (path.endsWith("/presets")) return Response.json([]);
        return Response.json({});
      },
    },
    { dom },
  );

  const { queryClient, revalidateSession } = await vite.ssrLoadModule(
    "/src/api/session.ts",
  );
  await revalidateSession();
  const { Connectors } = await vite.ssrLoadModule("/src/pages/Connectors.tsx");

  let setProps;
  function Host() {
    const [props, updateProps] = useState({
      scope: "workspace",
      org: adminOrg,
      workspace: ws,
    });
    setProps = updateProps;
    return h(Connectors, {
      account: accountId,
      tenancy: "multi_organization",
      ...props,
    });
  }

  const router = createMemoryRouter([{ path: "*", element: h(Host) }], {
    initialEntries: [`/${orgAId}/${ws1Id}/settings/connectors`],
  });

  const openComposioTab = async () => {
    await waitFor(() => !!button(dom, "Add connector"), "Add connector");
    await act(async () => {
      dom.reactProps(button(dom, "Add connector")).onClick();
    });
    await waitFor(() => dialogs(dom).length === 1, "ConnectorEditor dialog");
    const composioTab = dom.findAll(
      dialogs(dom)[0],
      (el) =>
        el.tagName === "BUTTON" && el.textContent.trim() === "Composio Cloud",
    )[0];
    assert.ok(composioTab, "Composio Cloud tab exists");
    await act(async () => {
      dom.reactProps(composioTab).onClick();
    });
  };

  try {
    await act(() =>
      root.render(
        h(
          QueryClientProvider,
          { client: queryClient },
          h(RouterProvider, { router }),
        ),
      ),
    );

    // 1. Workspace scope + Org Admin: banner AND Composio tab share admin copy (never "Ask an Organization Admin").
    await waitFor(
      () =>
        !!button(dom, "Add connector") &&
        dom.container.textContent.includes("Not configured"),
      "Workspace connectors and Composio status loaded",
    );
    assert.match(
      dom.container.textContent,
      /Add an Organization Composio API key in Organization settings/,
    );
    assert.doesNotMatch(dom.container.textContent, /Ask an Organization Admin/);
    await openComposioTab();
    assert.match(
      dialogs(dom)[0].textContent,
      /Composio Cloud is not configured/,
    );
    const orgLink = dom
      .findAll(dialogs(dom)[0], (el) => el.tagName === "A")
      .find((a) => a.textContent === "Configure key");
    assert.equal(
      orgLink?.getAttribute("href"),
      `/organization/${orgAId}/settings/connectors`,
    );
    await act(async () => {
      dom.reactProps(button(dom, "×", dialogs(dom)[0])).onClick();
    });

    // Suspended Org Admin sees read-only suspended guidance & Organization settings (no Configure key write CTA).
    const suspendedAdminOrg = makeOrg(
      orgAId,
      "Alpha Team",
      "owner",
      [ws],
      true,
    );
    await act(async () => {
      setProps({ scope: "workspace", org: suspendedAdminOrg, workspace: ws });
    });
    assert.match(
      dom.container.textContent,
      /Organization is suspended, so Composio configuration is read-only/,
    );
    assert.equal(
      dom
        .findAll(dom.container, (el) => el.tagName === "A")
        .find((a) => a.textContent === "Configure key"),
      undefined,
    );
    assert.ok(
      dom
        .findAll(dom.container, (el) => el.tagName === "A")
        .find((a) => a.textContent === "Organization settings"),
    );

    // 2. Workspace scope + non-Org-Admin member: points to Organization admin, NO org-settings link!
    await act(async () => {
      setProps({ scope: "workspace", org: memberOrg, workspace: ws });
    });
    await openComposioTab();
    assert.match(
      dialogs(dom)[0].textContent,
      /Composio Cloud is not configured/,
    );
    assert.match(dialogs(dom)[0].textContent, /Organization admin/i);
    assert.equal(
      dom.findAll(dialogs(dom)[0], (el) => el.tagName === "A").length,
      0,
      "non-admin must not receive an unauthorized org settings link",
    );
    await act(async () => {
      dom.reactProps(button(dom, "×", dialogs(dom)[0])).onClick();
    });

    // 3. Organization scope + Org Admin: clicking Configure Composio key reuses existing ComposioKeyDialog (no duplicate UI).
    await act(async () => {
      setProps({ scope: "organization", org: adminOrg });
    });
    await openComposioTab();
    const configureBtn = button(dom, "Configure Composio key", dialogs(dom)[0]);
    assert.ok(
      configureBtn,
      "Org Admin gets direct Configure Composio key action",
    );
    await act(async () => {
      dom.reactProps(configureBtn).onClick();
    });
    await waitFor(
      () =>
        dialogs(dom).length === 1 &&
        dialogs(dom)[0].textContent.includes("Configure Composio key") &&
        dom.findAll(dialogs(dom)[0], (el) => el.tagName === "INPUT").length ===
          1,
      "reused ComposioKeyDialog opens",
    );
  } finally {
    await queryClient.cancelQueries();
    await flush(2);
    await act(() => root.unmount());
    router.dispose();
    queryClient.clear();
  }
});
