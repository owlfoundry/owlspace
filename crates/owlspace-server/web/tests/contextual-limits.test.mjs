import assert from "node:assert/strict";
import { test } from "node:test";
import { setImmediate } from "node:timers/promises";
import { URL } from "node:url";
import { QueryClientProvider } from "@tanstack/react-query";
import { act, createElement as h } from "react";
import { createMemoryRouter, RouterProvider } from "react-router";
import { lifecycleHarness } from "./lifecycle-harness.mjs";
import { createTestDom } from "./test-dom.mjs";

const { File, Response } = globalThis;
const origin = "https://owlspace.test";
const orgId = "0194f320-1001-7000-8000-000000000000";
const workspaceId = "0194f320-2001-7000-8000-000000000000";
const account = "0194f320-9001-7000-8000-000000000000";
const manageUrl = `/manage/organizations/${orgId}`;
const path = { org: orgId, workspace: workspaceId };
const org = {
  organization_id: orgId,
  name: "Atlas",
  role: "admin",
  kind: "team",
  suspended: false,
  workspaces: [
    {
      workspace_id: workspaceId,
      name: "Studio",
      effective_role: "admin",
      lifecycle: "active",
      is_default: true,
    },
  ],
};
const sessionWith = (...context_actions) => ({
  account_id: account,
  email: "test@example.test",
  display_name: "Test User",
  csrf_token: "fixture",
  must_change_password: false,
  organizations: [org],
  capabilities: {
    surfaces: [
      {
        surface_id: "limits",
        scope: "organization",
        scope_id: orgId,
        slot: "navigation",
        href: manageUrl,
        label: "Limits",
        context_actions,
      },
    ],
  },
});
const action = (context, label, suffix) => ({
  context,
  label,
  href: `${manageUrl}/${suffix}`,
});
const rejection = (scope, metric, limit, current) => ({
  code: "quota_exceeded",
  scope,
  metric,
  limit,
  current,
  manage_url: `${manageUrl}?section=limits`,
});

async function harness(t, session, fetch) {
  const dom = createTestDom();
  dom.window.navigator = { userAgent: "Mozilla/5.0" };
  dom.window.matchMedia = () => ({
    matches: false,
    addEventListener() {},
    removeEventListener() {},
  });
  const NativeFormData = globalThis.FormData;
  class TestFormData extends NativeFormData {
    constructor(form) {
      super();
      if (!form) return;
      for (const input of dom.findAll(form, (el) =>
        ["INPUT", "TEXTAREA"].includes(el.tagName),
      )) {
        const name = input.name ?? input.getAttribute("name");
        if (name && !input.disabled) this.append(name, input.value);
      }
    }
  }
  let stop;
  t.after(async () => stop?.());
  let sessionReads = 0;
  const { vite, root } = await lifecycleHarness(
    t,
    {
      navigator: dom.window.navigator,
      HTMLElement: dom.HTMLElement,
      CSS: { supports: () => false },
      FormData: TestFormData,
      fetch: async (input, init) => {
        const url = new URL(
          typeof input === "string" ? input : input.url,
          origin,
        );
        if (url.pathname.endsWith("/auth/session")) {
          sessionReads++;
          return session
            ? Response.json(session)
            : new Response(null, { status: 401 });
        }
        return fetch?.(url, input, init) ?? Response.json({});
      },
    },
    { dom },
  );
  const api = await vite.ssrLoadModule("/src/api/session.ts");
  await api.revalidateSession();
  let router;
  stop = async () => {
    await act(async () => root.unmount());
    router?.dispose();
    api.queryClient.clear();
  };
  const load = (url) => vite.ssrLoadModule(url);
  const render = async (element, url) => {
    if (url) {
      router = createMemoryRouter(
        [
          { path: "/invite/:token", element },
          { path: "*", element },
        ],
        { initialEntries: [url] },
      );
      element = h(RouterProvider, { router });
    }
    await act(async () =>
      root.render(h(QueryClientProvider, { client: api.queryClient }, element)),
    );
  };
  const find = (predicate) => dom.findAll(dom.container, predicate)[0];
  const text = () => dom.container.textContent;
  const link = (label) =>
    find((el) => el.tagName === "A" && el.textContent.startsWith(label));
  const button = (label) =>
    find((el) => el.tagName === "BUTTON" && el.textContent === label);
  const named = (name) =>
    find(
      (el) =>
        el.tagName === "INPUT" && (el.name || el.getAttribute("name")) === name,
    );
  const click = (target) => act(async () => dom.reactProps(target).onClick());
  const submit = (form = find((el) => el.tagName === "FORM")) => {
    return act(async () =>
      dom
        .reactProps(form)
        .onSubmit({ currentTarget: form, preventDefault() {} }),
    );
  };
  async function waitFor(predicate) {
    const deadline = Date.now() + 1500;
    while (!predicate() && Date.now() < deadline)
      await act(async () => setImmediate());
    assert.ok(predicate(), text());
  }
  const returnFromManagement = async () => {
    await act(async () => {
      dom.document.visibilityState = "hidden";
      dom.document.dispatchEvent({ type: "visibilitychange" });
      dom.window.dispatchEvent({ type: "focus" });
      dom.document.visibilityState = "visible";
      dom.document.dispatchEvent({ type: "visibilitychange" });
      dom.window.dispatchEvent({ type: "focus" });
    });
  };
  return {
    api,
    dom,
    load,
    render,
    find,
    text,
    link,
    button,
    named,
    click,
    submit,
    waitFor,
    returnFromManagement,
    sessionReads: () => sessionReads,
  };
}

test("operation errors preserve quota details while unrelated limits cannot show a management action", async (t) => {
  const ui = await harness(
    t,
    sessionWith(action("storage", "Storage capacity", "storage")),
  );
  const { authorized } = await ui.load("/src/components/ui/Operations.tsx");
  const { ErrorState } = await ui.load("/src/components/ui/Surface.tsx");
  const failure = (error) => {
    try {
      authorized({ response: new Response(null, { status: 409 }), error });
    } catch (failure) {
      return failure;
    }
    assert.fail("Expected the operation to fail");
  };
  const storage = failure(
    rejection("organization", "space_files_organization_bytes", 100, 100),
  );
  assert.equal(storage.quota.manage_url, `${manageUrl}?section=limits`);
  assert.equal(storage.code, "quota_exceeded");
  await ui.render(h(ErrorState, { error: storage, quotaOrg: orgId }));
  assert.equal(
    ui.link("Storage capacity").getAttribute("href"),
    `${origin}${manageUrl}?section=limits`,
  );
  await ui.render(h(ErrorState, { error: storage, quotaOrg: "other-org" }));
  assert.equal(ui.link("Manage limits"), undefined);
  assert.match(ui.text(), /Ask an Organization admin/);
  for (const [scope, metric] of [
    ["personal", "personal_file_quota_bytes"],
    ["organization", "chat_files_pool_bytes"],
    ["workspace", "attachment_cap"],
  ]) {
    const error = failure(rejection(scope, metric, 4, 4));
    await ui.render(h(ErrorState, { error, quotaOrg: orgId }));
    assert.match(ui.text(), /Quota exceeded/);
    assert.doesNotMatch(ui.text(), /admin|Manage limits|Storage capacity/);
  }
  for (const unsafe of [
    12,
    "//outside.test/",
    "https://owlspace.test/manage",
    `${manageUrl}\\elsewhere`,
  ]) {
    const error = failure({
      ...rejection("organization", "workspaces", 2, 2),
      manage_url: unsafe,
    });
    assert.equal(error.quota.manage_url, undefined);
  }
  const min = failure(
    rejection("workspace", "min_schedule_interval_seconds", 1800, 900),
  );
  await ui.render(h(ErrorState, { error: min }));
  assert.match(ui.text(), /Shortest allowed interval: 30 minutes/);
  assert.doesNotMatch(ui.text(), /900|used/);
});

test("quota errors prefer the authorized response URL without changing the discovery label", async (t) => {
  const scenarios = [
    [
      "organization",
      "max_public_pages",
      "pages_count",
      "容量设置",
      "reason=pages_count&visibility=public",
    ],
    [
      "organization",
      "max_page_ttl_seconds",
      "pages_ttl",
      "有效期设置",
      "reason=pages_ttl&ttl=30d",
    ],
    [
      "workspace",
      "min_schedule_interval_seconds",
      "schedule_interval",
      "调度设置",
      "reason=schedule_interval&interval=60",
    ],
  ];
  const ui = await harness(
    t,
    sessionWith(
      ...scenarios.map(([, , context, label]) =>
        action(context, label, context),
      ),
    ),
  );
  const { ErrorState } = await ui.load("/src/components/ui/Surface.tsx");
  for (const [scope, metric, , label, query] of scenarios) {
    const error = new ui.api.QuotaError({
      ...rejection(scope, metric, 1800, 60),
      manage_url: `${manageUrl}?${query}`,
    });
    await ui.render(h(ErrorState, { error, quotaOrg: orgId }));
    assert.equal(
      ui.link(label)?.getAttribute("href"),
      `${origin}${manageUrl}?${query}`,
    );
  }
});

test("unsafe preferred URLs and proactive usage links keep the authorized discovery action", async (t) => {
  const ui = await harness(
    t,
    sessionWith(action("pages_count", "Page capacity", "pages")),
  );
  const { OrganizationLimitAction } = await ui.load(
    "/src/components/ui/Surface.tsx",
  );
  const props = { org: orgId, context: "pages_count", manageUrl };
  for (const preferredManageUrl of [
    undefined,
    `/unadvertised/organizations/${orgId}`,
    `${manageUrl}-other`,
    `/manage/organizations/${workspaceId}`,
    `https://external.test${manageUrl}`,
    `//external.test${manageUrl}`,
    `${manageUrl}/encoded%2froute`,
    `${manageUrl}//child`,
  ]) {
    await ui.render(
      h(OrganizationLimitAction, { ...props, preferredManageUrl }),
    );
    assert.equal(
      ui.link("Page capacity")?.getAttribute("href"),
      `${origin}${manageUrl}/pages`,
      preferredManageUrl,
    );
  }
});

test("quota recovery cannot link to a surface the caller was not granted", async (t) => {
  const session = sessionWith();
  session.capabilities.surfaces = [];
  const ui = await harness(t, session);
  const { ErrorState, OrganizationLimitAction } = await ui.load(
    "/src/components/ui/Surface.tsx",
  );
  const preferredManageUrl = `${manageUrl}?reason=pages_count`;
  const error = new ui.api.QuotaError({
    ...rejection("organization", "max_public_pages", 3, 3),
    manage_url: preferredManageUrl,
  });
  await ui.render(h(ErrorState, { error, quotaOrg: orgId }));
  assert.match(ui.text(), /Ask an Organization admin/);
  assert.equal(
    ui.find((el) => el.tagName === "A"),
    undefined,
  );
  await ui.render(
    h(OrganizationLimitAction, {
      org: orgId,
      context: "pages_count",
      preferredManageUrl,
      manageUrl,
    }),
  );
  assert.equal(ui.text(), "");
});

test("a rejected Workspace viewer promotion keeps the role dialog open and offers authorized seat management", async (t) => {
  const session = sessionWith(action("seats", "Seat capacity", "seats"));
  const viewerId = "0194f320-9002-7000-8000-000000000000";
  const viewer = {
    account_id: viewerId,
    display_name: "Avery Viewer",
    role: "viewer",
  };
  const workspaceApi = `/api/browser/organizations/${orgId}/workspaces/${workspaceId}`;
  const mutations = [];
  const ui = await harness(t, session, async (url, request) => {
    if (url.pathname === `${workspaceApi}/memberships`)
      return Response.json([viewer]);
    if (url.pathname === `${workspaceApi}/members`)
      return Response.json({ members: [viewer] });
    if (request.method === "PUT") {
      mutations.push([url.pathname, await request.json()]);
      return Response.json(rejection("organization", "billable_seats", 3, 3), {
        status: 409,
      });
    }
    return Response.json([viewer]);
  });
  const { Members } = await ui.load("/src/pages/Members.tsx");
  await ui.render(
    h(Members, {
      org,
      workspace: org.workspaces[0],
      tenancy: "multi_organization",
      session,
    }),
    "/members",
  );
  await ui.waitFor(() => ui.button("Edit role"));
  await ui.click(ui.button("Edit role"));
  const form = ui.find(
    (el) =>
      el.tagName === "FORM" &&
      ui.dom.findAll(
        el,
        (child) =>
          child.tagName === "BUTTON" && child.textContent === "Save role",
      ).length > 0,
  );
  assert.ok(form);
  await ui.click(
    ui.dom.findAll(
      form,
      (el) => el.tagName === "BUTTON" && el.textContent === "Viewer",
    )[0],
  );
  await ui.click(
    ui.find(
      (el) =>
        el.getAttribute("role") === "option" && el.textContent === "Member",
    ),
  );
  await ui.submit(form);
  await ui.waitFor(() => ui.link("Seat capacity"));
  assert.deepEqual(mutations, [
    [`${workspaceApi}/memberships/${viewerId}`, { role: "member" }],
  ]);
  const [seatAction] = ui.dom.findAll(
    form,
    (el) => el.tagName === "A" && el.textContent.startsWith("Seat capacity"),
  );
  assert.equal(
    seatAction?.getAttribute("href"),
    `${origin}${manageUrl}?section=limits`,
  );
});

test("invitation seat advisory falls back to the authorized usage URL without context actions", async (t) => {
  const session = sessionWith();
  delete session.capabilities.surfaces[0].context_actions;
  const usageUrl = `${manageUrl}?section=seats`;
  const ui = await harness(t, session, (url) =>
    url.pathname.endsWith("/usage")
      ? Response.json({ seats: { used: 3, limit: 3 }, manage_url: usageUrl })
      : Response.json([]),
  );
  const { OrganizationMemberships } = await ui.load("/src/pages/Members.tsx");
  await ui.render(
    h(OrganizationMemberships, {
      org,
      tenancy: "multi_organization",
      session,
      passwordReset: false,
    }),
    "/settings",
  );
  await ui.click(ui.button("Create invitation"));
  await ui.waitFor(() => ui.text().includes("needs an open seat"));
  assert.equal(
    ui.link("Manage limits")?.getAttribute("href"),
    `${origin}${usageUrl}`,
  );
});

test("seats are advisory for inviters; their viewer alternative submits without a seat", async (t) => {
  const session = sessionWith(action("seats", "Seat capacity", "seats"));
  const issued = [];
  const ui = await harness(t, session, async (url, request) => {
    if (url.pathname.endsWith("/usage"))
      return Response.json({ seats: { used: 3, limit: 3 } });
    if (url.pathname.endsWith("/invites") && request.method === "POST") {
      issued.push((await request.json()).role);
      return Response.json({ token: "a".repeat(64) }, { status: 201 });
    }
    return Response.json([]);
  });
  const { OrganizationMemberships } = await ui.load("/src/pages/Members.tsx");
  await ui.render(
    h(OrganizationMemberships, {
      org,
      tenancy: "multi_organization",
      session,
      passwordReset: false,
    }),
    "/settings",
  );
  const open = () => ui.click(ui.button("Create invitation"));
  await open();
  await ui.waitFor(() => ui.text().includes("needs an open seat"));
  assert.equal(ui.link("Seat capacity").getAttribute("target"), "_blank");
  assert.equal(ui.named("role").value, "member");
  await ui.submit();
  await ui.waitFor(() => issued.length === 1);
  await ui.click(
    ui.find(
      (el) =>
        el.tagName === "BUTTON" &&
        el.getAttribute("aria-label") === "Close dialog",
    ),
  );
  await open();
  await ui.waitFor(() => ui.button("Invite as a viewer (no seat required)"));
  await ui.click(ui.button("Invite as a viewer (no seat required)"));
  assert.equal(ui.named("role").value, "viewer");
  assert.doesNotMatch(ui.text(), /needs an open seat/);
  await ui.submit();
  await ui.waitFor(() => issued.length === 2);
  assert.deepEqual(issued, ["member", "viewer"]);
});

test("a Workspace admin without Organization ReadUsage sees no seat advisory", async (t) => {
  const memberOrg = { ...org, role: "member" };
  const session = {
    ...sessionWith(),
    organizations: [memberOrg],
    capabilities: { surfaces: [] },
  };
  let reads = 0;
  const ui = await harness(t, session, (url) => {
    if (url.pathname.endsWith("/usage")) {
      reads++;
      return Response.json({ seats: { used: 3, limit: 3 } });
    }
    return Response.json([]);
  });
  const { Members } = await ui.load("/src/pages/Members.tsx");
  await ui.render(
    h(Members, {
      org: memberOrg,
      workspace: org.workspaces[0],
      tenancy: "multi_organization",
      session,
    }),
    "/members?tab=invites",
  );
  await ui.click(ui.button("Create invitation"));
  assert.equal(ui.named("role").value, "member");
  assert.doesNotMatch(ui.text(), /needs an open seat/);
  assert.equal(reads, 0);
});

for (const signedIn of [true, false]) {
  test(`seat rejection directs the ${signedIn ? "signed-in" : "registering"} recipient to their inviter`, async (t) => {
    const session = signedIn
      ? sessionWith(action("seats", "Seat capacity", "seats"))
      : null;
    const ui = await harness(t, session, (url) => {
      if (url.pathname.includes("/invites/"))
        return Response.json({
          organization_name: "Other Organization",
          role: "member",
          auth_providers: ["local_password"],
        });
      assert.match(
        url.pathname,
        signedIn ? /\/auth\/invite$/ : /\/auth\/invite-registration$/,
      );
      return Response.json(rejection("organization", "billable_seats", 3), {
        status: 409,
      });
    });
    const { Invite } = await ui.load("/src/pages/Auth.tsx");
    await ui.render(h(Invite, { session }), `/invite/${"a".repeat(64)}`);
    await ui.waitFor(() => ui.text().includes("Other Organization"));
    if (signedIn) await ui.click(ui.button("Accept invitation"));
    else {
      ui.named("display_name").value = "Recipient";
      ui.named("email").value = "recipient@example.test";
      ui.named("password").value = "an example password";
      await ui.submit();
    }
    await ui.waitFor(() =>
      ui.text().includes("Ask the person who invited you"),
    );
    assert.equal(ui.link("Seat capacity"), undefined);
    assert.equal(ui.link("Manage limits"), undefined);
  });
}

test("Hosts expose separate TTL and count actions; returning refreshes limits once without resetting the publish draft", async (t) => {
  const session = sessionWith(action("pages_ttl", "Expiry settings", "expiry"));
  let pagesReads = 0;
  let full = true;
  const ui = await harness(t, session, (url) => {
    assert.equal(url.pathname, "/api/browser/hosted-pages");
    pagesReads++;
    return Response.json({
      items: [],
      limits: {
        counts: {
          private: { current: full ? 2 : 1, limit: 2 },
          public: { current: 0, limit: 3 },
          publishes_last_hour: { current: 0, limit: 10 },
        },
        ttl_options: [
          { preset: "1d", seconds: 86400, allowed: true },
          { preset: "7d", seconds: 604800, allowed: !full },
        ],
        can_publish: { private: !full, public: true },
        max_page_files: 10,
        max_file_size_bytes: 1024,
        manage_url: `${manageUrl}?section=pages`,
      },
    });
  });
  const { PublishPageDialog } = await ui.load(
    "/src/pages/files/PublishPageDialog.tsx",
  );
  const file = new File(["# demo"], "demo.md", { type: "text/markdown" });
  await ui.render(
    h(PublishPageDialog, {
      scope: { ...path, account, basePath: "/api/browser/hosted-pages" },
      source: { local: [{ key: "demo.md", path: "demo.md", file }] },
      close() {},
    }),
  );
  await ui.waitFor(
    () => ui.link("Expiry settings") && ui.link("Manage page count"),
  );
  assert.match(ui.text(), /Unpublish an older page/);
  const lifetime = ui.button("1 day");
  await ui.click(lifetime);
  const unavailableTtl = ui.find(
    (el) =>
      el.getAttribute?.("role") === "option" && el.textContent === "7 days",
  );
  assert.equal(unavailableTtl.getAttribute("aria-disabled"), "true");
  await ui.click(lifetime);
  assert.equal(
    ui.link("Expiry settings").getAttribute("href"),
    `${origin}${manageUrl}/expiry`,
  );
  const countLink = ui.link("Manage page count");
  assert.equal(
    countLink.getAttribute("href"),
    `${origin}${manageUrl}?section=pages`,
  );
  assert.equal(countLink.getAttribute("target"), "_blank");
  assert.notEqual(countLink.getAttribute("tabindex"), "-1");
  const input = ui.find(
    (el) =>
      el.tagName === "INPUT" &&
      (el.type === "password" || el.getAttribute("type") === "password"),
  );
  await act(async () =>
    ui.dom
      .reactProps(input)
      .onChange({ currentTarget: { value: "keep this draft" } }),
  );
  const reads = ui.sessionReads();
  full = false;
  await ui.click(countLink);
  await ui.returnFromManagement();
  await ui.waitFor(
    () => !ui.link("Manage page count") && !ui.link("Expiry settings"),
  );
  assert.equal(ui.sessionReads(), reads + 1);
  assert.equal(pagesReads, 2);
  assert.equal(input.value, "keep this draft");
  assert.doesNotMatch(ui.text(), /Unpublish an older page/);
});

test("schedule interval advisory falls back to the authorized usage URL without context actions", async (t) => {
  const session = sessionWith();
  delete session.capabilities.surfaces[0].context_actions;
  const usageUrl = `${manageUrl}?section=schedules`;
  const ui = await harness(t, session, (url) =>
    url.pathname.endsWith("/usage")
      ? Response.json({
          min_schedule_interval_seconds: 1800,
          manage_url: usageUrl,
        })
      : Response.json([]),
  );
  const { EditAutomation } = await ui.load(
    "/src/pages/automation/ScheduleDialog.tsx",
  );
  await ui.render(
    h(EditAutomation, {
      scope: path,
      kind: "schedule",
      agents: [],
      agentsReady: true,
      close() {},
    }),
  );
  const input = ui.named("interval");
  await act(async () =>
    ui.dom.reactProps(input).onChange({ currentTarget: { value: "900" } }),
  );
  await ui.waitFor(() => ui.button("Use 30 minutes"));
  assert.equal(
    ui.link("Manage limits")?.getAttribute("href"),
    `${origin}${usageUrl}`,
  );
});

test("a rejected schedule interval keeps the precise URL only for the rejected value", async (t) => {
  const requests = [];
  const refusedUrl = `${manageUrl}?reason=schedule_interval&interval=60`;
  const ui = await harness(
    t,
    sessionWith(action("schedule_interval", "Schedule settings", "schedules")),
    async (url, request) => {
      if (url.pathname.includes("/schedules/") && request.method === "PATCH") {
        requests.push(await request.json());
        return Response.json(
          {
            ...rejection(
              "workspace",
              "min_schedule_interval_seconds",
              1800,
              60,
            ),
            manage_url: refusedUrl,
          },
          { status: 409 },
        );
      }
      if (url.pathname.endsWith("/usage"))
        return Response.json({
          min_schedule_interval_seconds: 1800,
          manage_url: manageUrl,
        });
      return Response.json([]);
    },
  );
  const { EditAutomation } = await ui.load(
    "/src/pages/automation/ScheduleDialog.tsx",
  );
  const agent = {
    agent_id: "0194f320-9003-7000-8000-000000000000",
    name: "Scheduler",
    dispatch_eligible: true,
    credential_active: true,
    delivery_purposes: ["automation"],
  };
  const entry = {
    id: workspaceId,
    revision: 1,
    name: "Draft schedule",
    timing: { kind: "interval", interval_seconds: 3600 },
    timezone: "UTC",
    prompt: "Summarize open work",
    failure_limit: 3,
    target_agent_ids: [agent.agent_id],
  };
  await ui.render(
    h(EditAutomation, {
      scope: path,
      kind: "schedule",
      entry,
      agents: [agent],
      agentsReady: true,
      close() {
        assert.fail("A rejected schedule must remain open");
      },
    }),
  );
  const input = ui.named("interval");
  const setInterval = (value) =>
    act(async () =>
      ui.dom.reactProps(input).onChange({ currentTarget: { value } }),
    );
  await setInterval("60");
  await ui.waitFor(() => ui.link("Schedule settings"));
  assert.equal(
    ui.link("Schedule settings")?.getAttribute("href"),
    `${origin}${manageUrl}/schedules`,
  );
  await ui.submit();
  await ui.waitFor(() => requests.length === 1 && !ui.button("Save").disabled);
  assert.deepEqual(requests[0].timing, {
    kind: "interval",
    interval_seconds: 60,
  });
  assert.equal(
    ui.link("Schedule settings")?.getAttribute("href"),
    `${origin}${refusedUrl}`,
  );
  await setInterval("120");
  assert.equal(
    ui.link("Schedule settings")?.getAttribute("href"),
    `${origin}${manageUrl}/schedules`,
  );
  for (const mode of ["Cron", "One-time"]) {
    await ui.click(ui.button(mode));
    assert.equal(ui.link("Schedule settings"), undefined);
    assert.doesNotMatch(ui.text(), /Shortest allowed interval/);
  }
});

test("Schedule uses the Workspace minimum, keeps draft text and offers a one-click minimum on self-host", async (t) => {
  const session = { ...sessionWith(), capabilities: { surfaces: [] } };
  const ui = await harness(t, session, (url) =>
    url.pathname.endsWith("/usage")
      ? Response.json({ min_schedule_interval_seconds: 1800 })
      : Response.json([]),
  );
  const { EditAutomation } = await ui.load(
    "/src/pages/automation/ScheduleDialog.tsx",
  );
  await ui.render(
    h(EditAutomation, {
      scope: path,
      kind: "schedule",
      agents: [],
      agentsReady: true,
      close() {},
    }),
  );
  await ui.waitFor(() => ui.named("interval"));
  const input = ui.named("interval");
  await act(async () =>
    ui.dom.reactProps(input).onChange({ currentTarget: { value: "900" } }),
  );
  await ui.waitFor(() => ui.button("Use 30 minutes"));
  assert.match(ui.text(), /Shortest allowed interval: 30 minutes/);
  assert.equal(ui.link("Manage limits"), undefined);
  ui.named("name").value = "Draft schedule";
  await ui.click(ui.button("Use 30 minutes"));
  assert.equal(input.value, "1800");
  assert.equal(ui.named("name").value, "Draft schedule");
  assert.doesNotMatch(ui.text(), /Shortest allowed interval/);
});
