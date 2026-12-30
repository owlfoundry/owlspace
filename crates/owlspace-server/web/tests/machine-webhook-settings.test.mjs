import { orgKey, workspaceKey } from "../src/api/query-keys.ts";
import assert from "node:assert/strict";
import { test } from "node:test";
import { setImmediate } from "node:timers/promises";
import { URL } from "node:url";
import { QueryClientProvider } from "@tanstack/react-query";
import { act, createElement as h, useState } from "react";
import { createMemoryRouter, RouterProvider } from "react-router";
import { createTestDom } from "./test-dom.mjs";
import { lifecycleHarness } from "./lifecycle-harness.mjs";

const { Response } = globalThis;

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
      if (el.type === "checkbox") {
        const checked = el.checked ?? props?.checked ?? props?.defaultChecked;
        if (checked) this.append(name, el.value || "on");
        continue;
      }
      this.append(name, String(el.value ?? props?.value ?? ""));
    }
  }
}

function installBrowserShims(dom) {
  dom.window.navigator = { userAgent: "Mozilla/5.0" };
  dom.window.matchMedia = () => ({
    matches: false,
    addEventListener() {},
    removeEventListener() {},
  });
}

const orgAId = "0194f320-1001-7000-8000-000000000000";
const orgBId = "0194f320-1002-7000-8000-000000000000";
const ws1Id = "0194f320-2001-7000-8000-000000000000";
const ws2Id = "0194f320-2002-7000-8000-000000000000";
const wsUnlistedId = "0194f320-2099-7000-8000-000000000000";
const accountId = "0194f320-9001-7000-8000-000000000000";
const localOwnId = "0194f320-5001-7000-8000-000000000000";
const localOtherId = "0194f320-5002-7000-8000-000000000000";
const cloudId = "0194f320-5003-7000-8000-000000000000";
const managedId = "0194f320-5004-7000-8000-000000000000";
const syntheticSecret = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";

const makeWs = (id, name, role = "admin", lifecycle = "active") => ({
  workspace_id: id,
  name,
  is_default: id === ws1Id,
  lifecycle,
  effective_role: role,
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
  csrf_token: "csrf-synthetic-token",
  must_change_password: false,
  organizations,
  capabilities: {
    auth_owlauth: false,
    auth_local_password: true,
    auth_local_signup: false,
    tenancy_mode: "multi_organization",
    space_files_enabled: true,
    surfaces: [],
    organization_badges: [],
    notices: [],
    web_push_vapid_public_key: null,
    cli_install: { source: "github", auto_upgrade: true },
  },
});

const flush = async (turns = 3) => {
  await act(async () => {
    for (let i = 0; i < turns; i += 1) await setImmediate();
  });
};

const waitFor = async (predicate, label, timeoutMs = 4000) => {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    if (predicate()) return;
    await flush(1);
  }
  throw new Error(`Timed out waiting for: ${label}`);
};

const buttons = (dom, scope = dom.container) =>
  dom.findAll(scope, (el) => el.tagName === "BUTTON");

const button = (dom, label, scope = dom.container) =>
  buttons(dom, scope).find((el) => el.textContent.trim() === label);

const dialogs = (dom) =>
  dom.findAll(dom.container, (el) => el.tagName === "DIALOG");

const openActionMenu = async (dom, scope = dom.container) => {
  const trigger = buttons(dom, scope).find(
    (el) => el.textContent.trim() === "⋯",
  );
  assert.ok(trigger, "action menu trigger exists");
};

test("Local Daemon retirement enforces authority, separates revoke/cloud/managed lifecycles, requires confirmation, and handles success & failure", async (t) => {
  const dom = createTestDom();
  installBrowserShims(dom);
  const ws1 = makeWs(ws1Id, "Studio", "admin", "active");
  const ws2 = makeWs(ws2Id, "Archive", "admin", "archived");
  let currentOrg = makeOrg(orgAId, "Alpha Team", "owner", [ws1, ws2], false);
  let registrations = [
    {
      organization_id: orgAId,
      machine_id: localOwnId,
      name: "Workstation-A",
      kind: "local_daemon",
      owned_by_me: true,
      credential_active: true,
      workspace_ids: [ws1Id],
      observed_runtime_capabilities: null,
    },
    {
      organization_id: orgAId,
      machine_id: localOtherId,
      name: "Teammate-Laptop",
      kind: "local_daemon",
      owned_by_me: false,
      credential_active: false,
      workspace_ids: [ws1Id],
      observed_runtime_capabilities: null,
    },
    {
      organization_id: orgAId,
      machine_id: managedId,
      name: "Workspace-Managed",
      kind: "managed_service",
      owned_by_me: false,
      credential_active: true,
      workspace_ids: [ws1Id],
      observed_runtime_capabilities: null,
    },
  ];
  const cloudConnections = [
    {
      organization_id: orgAId,
      machine_id: cloudId,
      owner_account_id: accountId,
      name: "Cloud-Runner",
      provider_kind: "a13n_service",
      base_url: "https://cloud.example.test",
      api_key_configured: true,
      workspace_scope: "selected_workspaces",
      workspace_ids: [ws1Id],
    },
  ];

  let retireStatus = 500;
  const retireCalls = [];
  const revokeCalls = [];

  const { vite, root } = await lifecycleHarness(
    t,
    {
      HTMLElement: dom.HTMLElement,
      CSS: { supports: () => false },
      navigator: dom.window.navigator,
      location: { origin: "https://owlspace.test" },
      fetch: async (request) => {
        const path = new URL(request.url).pathname;
        if (path.endsWith("/auth/session"))
          return Response.json(makeSession([currentOrg]));
        if (path.endsWith("/machines") && request.method === "GET")
          return Response.json(registrations);
        if (path.endsWith("/cloud/connections") && request.method === "GET")
          return Response.json(cloudConnections);
        if (path.endsWith("/runtime-accounts") && request.method === "GET")
          return Response.json({
            accounts: [],
            device_login_providers: [],
            registered_slots: [],
            reporting: { state: "unknown" },
          });
        if (path.endsWith("/credential") && request.method === "DELETE") {
          revokeCalls.push(path);
          registrations = registrations.map((item) =>
            path.includes(item.machine_id)
              ? { ...item, credential_active: false }
              : item,
          );
          return new Response(null, { status: 204 });
        }
        if (
          path.includes(`/organizations/${orgAId}/machines/`) &&
          request.method === "DELETE"
        ) {
          retireCalls.push({ path, body: await request.text() });
          if (retireStatus !== 204) {
            return Response.json({ code: "error" }, { status: retireStatus });
          }
          const retiredId = path.split("/").at(-1);
          registrations = registrations.filter(
            (item) => item.machine_id !== retiredId,
          );
          return new Response(null, { status: 204 });
        }
        return Response.json({});
      },
    },
    { dom },
  );

  const { queryClient, revalidateSession } = await vite.ssrLoadModule(
    "/src/api/session.ts",
  );
  await revalidateSession();
  const { MachinesPage } = await vite.ssrLoadModule("/src/pages/Machines.tsx");
  const { NavigationGuard, useShellGuard } = await vite.ssrLoadModule(
    "/src/shell/NavigationGuard.tsx",
  );

  let setOrg;
  function Host() {
    const [org, updateOrg] = useState(currentOrg);
    setOrg = updateOrg;
    const guard = useShellGuard(false);
    return h(
      NavigationGuard,
      { guard },
      h(MachinesPage, {
        org,
        tenancy: "multi_organization",
        account: accountId,
      }),
    );
  }

  const router = createMemoryRouter(
    [
      {
        path: `/organization/${orgAId}/settings/machines`,
        element: h(Host),
      },
    ],
    {
      initialEntries: [
        `/organization/${orgAId}/settings/machines?machine=${localOwnId}`,
      ],
    },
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
    await waitFor(
      () => dom.container.textContent.includes("Workstation-A"),
      "local machine detail loaded",
    );

    // 1. Revoke credential is distinct from permanent retirement (only revokes credential).
    await openActionMenu(dom);
    assert.ok(button(dom, "Revoke credential"));
    assert.ok(button(dom, "Delete machine"));
    await act(async () => {
      dom.reactProps(button(dom, "Revoke credential")).onClick();
    });
    await waitFor(() => dialogs(dom).length === 1, "revoke confirm dialog");
    assert.match(dialogs(dom)[0].textContent, /recover it later/);
    await act(async () => {
      dom
        .reactProps(button(dom, "Revoke credential", dialogs(dom)[0]))
        .onClick();
    });
    await waitFor(
      () => revokeCalls.length === 1 && dialogs(dom).length === 0,
      "credential revoked",
    );
    assert.equal(retireCalls.length, 0);

    // 2. Permanent retirement requires explicit acknowledgment checkbox; 500 error preserves dialog; 204 retires & navigates back.
    await openActionMenu(dom);
    assert.equal(button(dom, "Revoke credential"), undefined);
    await act(async () => {
      dom.reactProps(button(dom, "Delete machine")).onClick();
    });
    await waitFor(() => dialogs(dom).length === 1, "retire dialog");
    assert.match(dialogs(dom)[0].textContent, /Workstation-A/);
    assert.match(dialogs(dom)[0].textContent, /can’t be recovered/);
    assert.match(dialogs(dom)[0].textContent, /Studio/);
    const retireSubmitBtn = () =>
      button(dom, "Delete machine", dialogs(dom)[0]);
    assert.equal(retireSubmitBtn().disabled, true);
    const retireForm = dom.findAll(
      dialogs(dom)[0],
      (el) => el.tagName === "FORM",
    )[0];
    await act(async () => {
      dom.reactProps(retireForm).onSubmit({ preventDefault() {} });
    });
    assert.equal(
      retireCalls.length,
      0,
      "unacknowledged form submit must not issue DELETE",
    );

    const confirmBox = dom.findAll(
      dialogs(dom)[0],
      (el) => el.tagName === "INPUT" && el.type === "checkbox",
    )[0];
    await act(async () => {
      dom.reactProps(confirmBox).onChange({ currentTarget: { checked: true } });
    });
    assert.equal(retireSubmitBtn().disabled, false);

    // Failed DELETE (500) keeps dialog open and reports error.
    await act(async () => {
      dom.reactProps(retireSubmitBtn()).onClick();
    });
    await waitFor(
      () =>
        retireCalls.length === 1 &&
        dom.findAll(
          dialogs(dom)[0],
          (el) => el.getAttribute("role") === "alert",
        ).length > 0,
      "retire 500 error shown",
    );
    assert.equal(retireCalls[0].body, "");

    // Successful DELETE (204) removes device, invalidates fleet/usage, and navigates back to directory.
    queryClient.setQueryData(orgKey(orgAId, "organization-usage", "usage"), {
      seeded: true,
    });
    queryClient.setQueryData(
      workspaceKey(
        { org: orgAId, workspace: ws1Id },
        "roster",
        "mention-candidates",
      ),
      [],
    );
    retireStatus = 204;
    await act(async () => {
      dom.reactProps(retireSubmitBtn()).onClick();
    });
    await waitFor(
      () =>
        router.state.location.search === "" &&
        !dom
          .findAll(dom.container, (el) => el.tagName === "LI")
          .some((li) => li.textContent.includes("Workstation-A")),
      "navigated back and retired machine removed from list",
    );
    assert.equal(retireCalls.length, 2);
    assert.match(dom.container.textContent, /Deleted “Workstation-A”/);
    assert.equal(
      queryClient.getQueryState(orgKey(orgAId, "organization-usage", "usage"))
        ?.isInvalidated,
      true,
    );
    assert.equal(
      queryClient.getQueryState(
        workspaceKey(
          { org: orgAId, workspace: ws1Id },
          "roster",
          "mention-candidates",
        ),
      )?.isInvalidated,
      true,
    );
    // Workspace-owned managed_service is never listed as a Local Daemon.
    assert.doesNotMatch(dom.container.textContent, /Workspace-Managed/);

    // 3. Cloud connection uses Disconnect, never Local Daemon Retire or Recovery.
    await act(async () => {
      await router.navigate(
        `/organization/${orgAId}/settings/machines?machine=${cloudId}`,
      );
    });
    await waitFor(
      () => dom.container.textContent.includes("Cloud-Runner"),
      "cloud detail loaded",
    );
    await openActionMenu(dom);
    assert.ok(button(dom, "Disconnect"));
    assert.equal(button(dom, "Delete machine"), undefined);
    assert.equal(button(dom, "Generate recovery code"), undefined);

    // 4. Org Admin can still permanently retire another member's Local Daemon even when org is suspended,
    // while viewer loses retire access immediately.
    await act(async () => {
      currentOrg = makeOrg(orgAId, "Alpha Team", "admin", [ws1, ws2], true);
      setOrg(currentOrg);
      await router.navigate(
        `/organization/${orgAId}/settings/machines?machine=${localOtherId}`,
      );
    });
    await waitFor(
      () => dom.container.textContent.includes("Teammate-Laptop"),
      "teammate machine loaded under suspended org",
    );
    assert.match(
      dom.container.textContent,
      /Only the owner can generate a recovery code/,
    );
    assert.equal(button(dom, "Generate recovery code"), undefined);
    await openActionMenu(dom);
    assert.ok(button(dom, "Delete machine"));
    await act(async () => {
      dom.reactProps(button(dom, "Delete machine")).onClick();
    });
    await waitFor(() => dialogs(dom).length === 1, "admin retire dialog open");
    // Access loss (demoted to viewer) immediately closes retire dialog.
    await act(async () => {
      currentOrg = makeOrg(orgAId, "Alpha Team", "viewer", [ws1, ws2], true);
      setOrg(currentOrg);
    });
    await waitFor(
      () => dialogs(dom).length === 0,
      "retire dialog closed on access loss",
    );
  } finally {
    await queryClient.cancelQueries();
    await flush(2);
    await act(() => root.unmount());
    router.dispose();
    queryClient.clear();
  }
});

test("Revoked Local Daemon recovery issues one-time code only for active-org owner, guards close, and clears on recovery or org switch", async (t) => {
  const dom = createTestDom();
  installBrowserShims(dom);
  const ws1 = makeWs(ws1Id, "Studio", "member", "active");
  let currentOrg = makeOrg(orgAId, "Alpha Team", "member", [ws1], false);
  const orgB = makeOrg(orgBId, "Bravo Labs", "member", [], false);
  let registrations = [
    {
      organization_id: orgAId,
      machine_id: localOwnId,
      name: "Workstation-A",
      kind: "local_daemon",
      owned_by_me: true,
      credential_active: false,
      workspace_ids: [ws1Id],
      observed_runtime_capabilities: null,
    },
  ];
  const enrollmentBodies = [];
  let recoveryHold = null;

  const { vite, root } = await lifecycleHarness(
    t,
    {
      HTMLElement: dom.HTMLElement,
      CSS: { supports: () => false },
      navigator: dom.window.navigator,
      location: { origin: "https://owlspace.test" },
      fetch: async (request) => {
        const path = new URL(request.url).pathname;
        if (path.endsWith("/auth/session"))
          return Response.json(makeSession([currentOrg, orgB]));
        if (path.endsWith(`/organizations/${orgAId}/machines`))
          return Response.json(registrations);
        if (path.endsWith(`/organizations/${orgBId}/machines`))
          return Response.json([]);
        if (path.endsWith("/runtime-accounts"))
          return Response.json({
            accounts: [],
            device_login_providers: [],
            registered_slots: [],
            reporting: { state: "unknown" },
          });
        if (
          path.endsWith("/machine-enrollments") &&
          request.method === "POST"
        ) {
          const body = await request.json();
          enrollmentBodies.push(body);
          if (recoveryHold) await recoveryHold.promise;
          return Response.json(
            {
              code: "owls_enroll_synthetic_recover",
              setup_id: "0194f320-8888-7000-8000-000000000000",
              expires_at: "2027-01-01T00:00:00Z",
            },
            { status: 201 },
          );
        }
        return Response.json([]);
      },
    },
    { dom },
  );

  const { queryClient, revalidateSession } = await vite.ssrLoadModule(
    "/src/api/session.ts",
  );
  await revalidateSession();
  const { MachinesPage } = await vite.ssrLoadModule("/src/pages/Machines.tsx");
  const { NavigationGuard, useShellGuard } = await vite.ssrLoadModule(
    "/src/shell/NavigationGuard.tsx",
  );

  let setOrg;
  function Host() {
    const [org, updateOrg] = useState(currentOrg);
    setOrg = updateOrg;
    const guard = useShellGuard(false);
    return h(
      NavigationGuard,
      { guard },
      h(MachinesPage, {
        org,
        tenancy: "multi_organization",
        account: accountId,
      }),
    );
  }

  const router = createMemoryRouter(
    [
      { path: `/organization/${orgAId}/settings/machines`, element: h(Host) },
      { path: `/organization/${orgBId}/settings/machines`, element: h(Host) },
    ],
    {
      initialEntries: [
        `/organization/${orgAId}/settings/machines`,
        `/organization/${orgAId}/settings/machines?machine=${localOwnId}`,
      ],
    },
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
    await waitFor(
      () => !!button(dom, "Generate recovery code"),
      "owner recovery CTA visible",
    );

    // Pending recovery issuance locks same-path Back navigation so the one-time result is not lost.
    recoveryHold = Promise.withResolvers();
    await act(async () => {
      dom.reactProps(button(dom, "Generate recovery code")).onClick();
    });
    await act(async () => {
      await router.navigate(-1);
    });
    assert.equal(
      router.state.location.search,
      `?machine=${localOwnId}`,
      "pending recovery issuance blocks same-path Back",
    );
    recoveryHold.resolve();
    recoveryHold = undefined;
    await waitFor(() => dialogs(dom).length === 1, "recovery dialog opened");
    assert.deepEqual(enrollmentBodies, [
      {
        kind: "local_daemon",
        workspace_ids: [],
        recovery_machine_id: localOwnId,
      },
    ]);
    assert.match(
      dialogs(dom)[0].textContent,
      /owlspace enroll https:\/\/owlspace\.test --recover-enrollment --token owls_enroll_synthetic_recover/,
    );
    assert.match(
      dialogs(dom)[0].textContent,
      /0194f320-8888-7000-8000-000000000000/,
    );
    assert.doesNotMatch(dialogs(dom)[0].textContent, /<alias>/);

    // Same-path POP (Back from ?machine=... to list) opens NavigationGuard confirmation; Cancel preserves code.
    await act(async () => {
      await router.navigate(-1);
    });
    await waitFor(
      () => dialogs(dom).length === 2,
      "same-path POP opens NavigationGuard discard dialog",
    );
    const guardDialog = () => dialogs(dom)[1];
    assert.match(
      guardDialog().textContent,
      /This one-time token will not be shown again/,
    );
    assert.equal(router.state.location.search, `?machine=${localOwnId}`);
    await act(async () => {
      dom.reactProps(button(dom, "Cancel", guardDialog())).onClick();
    });
    await waitFor(() => dialogs(dom).length === 1, "Cancel kept recovery code");
    assert.match(dialogs(dom)[0].textContent, /owls_enroll_synthetic_recover/);

    // Confirming Discard proceeds with same-path POP to list.
    await act(async () => {
      await router.navigate(-1);
    });
    await waitFor(() => dialogs(dom).length === 2, "guard reopened on Back");
    await act(async () => {
      dom.reactProps(button(dom, "Discard changes", guardDialog())).onClick();
    });
    await waitFor(
      () => router.state.location.search === "" && dialogs(dom).length === 0,
      "Discard navigated back to Machines list",
    );

    // Re-enter detail, re-issue code, verify × confirm and active-credential auto-clear.
    await act(async () => {
      await router.navigate(
        `/organization/${orgAId}/settings/machines?machine=${localOwnId}`,
      );
    });
    await waitFor(
      () => !!button(dom, "Generate recovery code"),
      "detail reopened",
    );
    await act(async () => {
      dom.reactProps(button(dom, "Generate recovery code")).onClick();
    });
    await waitFor(() => dialogs(dom).length === 1, "recovery dialog reopened");

    // Dismissing with × asks for confirmation; Cancel keeps it; Done closes directly.
    await act(async () => {
      dom.reactProps(button(dom, "×", dialogs(dom)[0])).onClick();
    });
    assert.ok(button(dom, "Close dialog", dialogs(dom)[0]));
    await act(async () => {
      dom.reactProps(button(dom, "Cancel", dialogs(dom)[0])).onClick();
    });
    assert.ok(button(dom, "Done", dialogs(dom)[0]));

    // Refreshing after CLI redemption marks credential active -> closes recovery dialog automatically.
    registrations = [{ ...registrations[0], credential_active: true }];
    await act(async () => {
      dom.reactProps(button(dom, "Refresh status", dialogs(dom)[0])).onClick();
    });
    await waitFor(
      () =>
        dialogs(dom).length === 0 &&
        dom.container.textContent.includes("Enrolled"),
      "recovery dialog closed once credential became active",
    );

    // Suspended org hides Generate recovery code even when revoked.
    registrations = [{ ...registrations[0], credential_active: false }];
    await act(async () => {
      currentOrg = makeOrg(orgAId, "Alpha Team", "member", [ws1], true);
      setOrg(currentOrg);
      await queryClient.invalidateQueries({
        predicate: ({ queryKey: [key] }) =>
          key.domain === "organization-machines",
      });
    });
    await waitFor(
      () => dom.container.textContent.includes("The organization is suspended"),
      "suspended recovery hint shown",
    );
    assert.equal(button(dom, "Generate recovery code"), undefined);

    // Access loss while recovery POST is in flight unlocks navigation and discards late code.
    await act(async () => {
      currentOrg = makeOrg(orgAId, "Alpha Team", "member", [ws1], false);
      setOrg(currentOrg);
    });
    await waitFor(
      () => !!button(dom, "Generate recovery code"),
      "CTA restored",
    );
    recoveryHold = Promise.withResolvers();
    await act(async () => {
      dom.reactProps(button(dom, "Generate recovery code")).onClick();
    });
    await act(async () => {
      currentOrg = makeOrg(orgAId, "Alpha Team", "viewer", [ws1], false);
      setOrg(currentOrg);
    });
    await act(async () => {
      await router.navigate(`/organization/${orgBId}/settings/machines`);
      setOrg(orgB);
    });
    recoveryHold.resolve();
    await flush(4);
    assert.equal(
      router.state.location.pathname,
      `/organization/${orgBId}/settings/machines`,
      "access loss releases pending lock",
    );
    assert.equal(
      dialogs(dom).length,
      0,
      "late recovery code from Org A must not open in Org B",
    );
  } finally {
    await queryClient.cancelQueries();
    await flush(2);
    await act(() => root.unmount());
    router.dispose();
    queryClient.clear();
  }
});

test("Organization Webhooks manage all vs non-empty selected Workspaces, preserve omitted PATCH targets & unlisted IDs, and show scope in 409 conflicts", async (t) => {
  const dom = createTestDom();
  installBrowserShims(dom);
  const ws1 = makeWs(ws1Id, "Studio", "admin", "active");
  const ws2 = makeWs(ws2Id, "Archive", "admin", "archived");
  let currentOrg = makeOrg(orgAId, "Alpha Team", "owner", [ws1, ws2], false);
  const catalog = ["card.created", "card.moved"];
  let webhooks = [
    {
      id: "0194f320-6001-7000-8000-000000000000",
      organization_id: orgAId,
      workspace_id: null,
      target_workspace_ids: [ws1Id, wsUnlistedId],
      url: "https://hooks.example.test/scoped",
      enabled: true,
      event_types: ["card.created"],
      revision: 1,
      created_at: "2026-12-27T00:00:00Z",
      updated_at: "2026-12-27T00:00:00Z",
    },
  ];
  const posts = [];
  const patches = [];
  let conflictTarget = undefined;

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
      location: { origin: "https://owlspace.test" },
      fetch: async (request) => {
        const path = new URL(request.url).pathname;
        if (path.endsWith("/auth/session"))
          return Response.json(makeSession([currentOrg]));
        if (path.endsWith("/webhooks") && request.method === "GET")
          return Response.json({ webhooks, event_types: catalog });
        if (path.endsWith("/webhooks") && request.method === "POST") {
          const body = await request.json();
          posts.push(body);
          const created = {
            id: "0194f320-6002-7000-8000-000000000000",
            organization_id: orgAId,
            workspace_id: null,
            target_workspace_ids: body.target_workspace_ids ?? null,
            url: body.url,
            enabled: body.enabled,
            event_types: body.event_types,
            revision: 1,
            created_at: "2026-12-27T00:00:00Z",
            updated_at: "2026-12-27T00:00:00Z",
          };
          webhooks = [...webhooks, created];
          return Response.json(created, { status: 201 });
        }
        if (path.includes("/webhooks/") && request.method === "PATCH") {
          const body = await request.json();
          patches.push(body);
          const id = path.split("/").at(-1);
          if (conflictTarget !== undefined) {
            const nextTargets = conflictTarget;
            conflictTarget = undefined;
            webhooks = webhooks.map((entry) =>
              entry.id === id
                ? {
                    ...entry,
                    revision: entry.revision + 1,
                    target_workspace_ids: nextTargets,
                  }
                : entry,
            );
            return Response.json({ code: "conflict" }, { status: 409 });
          }
          let updated;
          webhooks = webhooks.map((entry) => {
            if (entry.id !== id) return entry;
            updated = {
              ...entry,
              enabled: body.enabled ?? entry.enabled,
              event_types: body.event_types ?? entry.event_types,
              target_workspace_ids: Object.hasOwn(body, "target_workspace_ids")
                ? body.target_workspace_ids
                : entry.target_workspace_ids,
              revision: entry.revision + 1,
            };
            return updated;
          });
          return Response.json(updated);
        }
        return Response.json({});
      },
    },
    { dom },
  );

  const { queryClient, revalidateSession } = await vite.ssrLoadModule(
    "/src/api/session.ts",
  );
  await revalidateSession();
  const { Webhooks } = await vite.ssrLoadModule("/src/pages/Webhooks.tsx");

  let setOrg;
  function Host() {
    const [org, updateOrg] = useState(currentOrg);
    setOrg = updateOrg;
    return h(Webhooks, { org });
  }

  try {
    await act(() =>
      root.render(h(QueryClientProvider, { client: queryClient }, h(Host))),
    );
    await waitFor(
      () =>
        dom.container.textContent.includes("https://hooks.example.test/scoped"),
      "org webhooks loaded",
    );
    // List row shows known Studio + unlisted ID pill without dropping it.
    assert.match(dom.container.textContent, /Studio/);
    assert.match(dom.container.textContent, new RegExp(wsUnlistedId));

    // 1. Edit without changing target scope -> PATCH OMITS target_workspace_ids (preserves unlisted ID!).
    await openActionMenu(dom);
    await act(async () => {
      dom.reactProps(button(dom, "Edit webhook")).onClick();
    });
    await waitFor(() => dialogs(dom).length === 1, "edit webhook dialog");
    assert.match(
      dialogs(dom)[0].textContent,
      /Some selected workspaces aren’t listed/,
    );
    const editForm = () =>
      dom.findAll(dialogs(dom)[0], (el) => el.tagName === "FORM")[0];
    await act(async () => {
      dom
        .reactProps(editForm())
        .onSubmit({ preventDefault() {}, currentTarget: editForm() });
    });
    await waitFor(
      () => patches.length === 1 && dialogs(dom).length === 0,
      "untouched PATCH succeeded",
    );
    assert.equal(
      Object.hasOwn(patches[0], "target_workspace_ids"),
      false,
      "untouched scope must omit target_workspace_ids on PATCH",
    );
    assert.deepEqual(webhooks[0].target_workspace_ids, [ws1Id, wsUnlistedId]);

    // 2. Untouched scope + 409 where server changed scope to null -> Use latest version syncs selector to All and retry still omits target_workspace_ids.
    await openActionMenu(dom);
    await act(async () => {
      dom.reactProps(button(dom, "Edit webhook")).onClick();
    });
    await waitFor(() => dialogs(dom).length === 1, "edit dialog untouched 409");
    conflictTarget = null;
    await act(async () => {
      dom
        .reactProps(editForm())
        .onSubmit({ preventDefault() {}, currentTarget: editForm() });
    });
    await waitFor(
      () => dialogs(dom)[0].textContent.includes("Use latest version"),
      "untouched 409 conflict banner shown",
    );
    await act(async () => {
      dom
        .reactProps(button(dom, "Use latest version", dialogs(dom)[0]))
        .onClick();
    });
    await waitFor(
      () => !dialogs(dom)[0].textContent.includes(wsUnlistedId),
      "accepting latest revision synced untouched selector away from stale unlisted ID",
    );
    assert.equal(
      button(
        dom,
        "All workspaces that inherit settings",
        dialogs(dom)[0],
      )?.getAttribute("aria-checked"),
      "true",
    );
    await act(async () => {
      dom
        .reactProps(editForm())
        .onSubmit({ preventDefault() {}, currentTarget: editForm() });
    });
    await waitFor(
      () => patches.length === 3 && dialogs(dom).length === 0,
      "untouched 409 retry succeeded",
    );
    assert.equal(
      Object.hasOwn(patches[2], "target_workspace_ids"),
      false,
      "untouched scope after Use latest version still omits target_workspace_ids",
    );
    assert.equal(webhooks[0].target_workspace_ids, null);

    // 3. Actively edited scope + 409 preserves user draft after Use latest version and sends selected array!
    await openActionMenu(dom);
    await act(async () => {
      dom.reactProps(button(dom, "Edit webhook")).onClick();
    });
    await waitFor(() => dialogs(dom).length === 1, "edit dialog edited 409");
    await act(async () => {
      dom
        .reactProps(button(dom, "Selected Workspaces", dialogs(dom)[0]))
        .onClick();
    });
    const editWsPicker = buttons(dom, dialogs(dom)[0]).find((el) =>
      el.textContent.includes("Choose Workspaces"),
    );
    await act(async () => {
      dom.reactProps(editWsPicker).onClick();
    });
    const studioOption = dom
      .findAll(dom.container, (el) => el.getAttribute("role") === "option")
      .find((el) => el.textContent.includes("Studio"));
    await act(async () => {
      dom.reactProps(studioOption).onClick();
    });
    conflictTarget = [ws2Id];
    await act(async () => {
      dom
        .reactProps(editForm())
        .onSubmit({ preventDefault() {}, currentTarget: editForm() });
    });
    await waitFor(
      () => dialogs(dom)[0].textContent.includes("Use latest version"),
      "edited 409 conflict banner shown",
    );
    assert.match(
      dialogs(dom)[0].textContent,
      /Archive \(Archived\)/,
      "EditConflict shows server's updated target_workspace_ids",
    );
    await act(async () => {
      dom
        .reactProps(button(dom, "Use latest version", dialogs(dom)[0]))
        .onClick();
    });
    assert.equal(
      button(dom, "Selected Workspaces", dialogs(dom)[0])?.getAttribute(
        "aria-checked",
      ),
      "true",
      "edited scope draft preserved on Use latest version",
    );
    await act(async () => {
      dom
        .reactProps(editForm())
        .onSubmit({ preventDefault() {}, currentTarget: editForm() });
    });
    await waitFor(
      () => patches.length === 5 && dialogs(dom).length === 0,
      "edited 409 retry sent user's selected workspace target",
    );
    assert.deepEqual(patches[4].target_workspace_ids, [ws1Id]);

    // 3. Create dialog rejects empty selected subset (0 POSTs), then accepts archived Workspace selection.
    await act(async () => {
      dom.reactProps(button(dom, "Create webhook")).onClick();
    });
    await waitFor(() => dialogs(dom).length === 1, "create webhook dialog");
    const urlInput = dom.findAll(
      dialogs(dom)[0],
      (el) => el.tagName === "INPUT" && el.name === "url",
    )[0];
    const secretInput = dom.findAll(
      dialogs(dom)[0],
      (el) => el.tagName === "INPUT" && el.name === "signing_secret",
    )[0];
    urlInput.value = "https://hooks.example.test/new";
    secretInput.value = syntheticSecret;
    // Select all events so event validation passes.
    await act(async () => {
      dom.reactProps(button(dom, "Select all", dialogs(dom)[0])).onClick();
    });
    // Switch to Selected Workspaces with 0 chosen -> validation error, 0 POSTs.
    await act(async () => {
      dom
        .reactProps(button(dom, "Selected Workspaces", dialogs(dom)[0]))
        .onClick();
    });
    await act(async () => {
      dom
        .reactProps(editForm())
        .onSubmit({ preventDefault() {}, currentTarget: editForm() });
    });
    await waitFor(
      () =>
        dialogs(dom)[0].textContent.includes("Select at least one Workspace"),
      "empty subset validation shown",
    );
    assert.equal(posts.length, 0);

    // Choose archived workspace "Archive" from MultiSelect -> POST sends sorted array [ws2Id].
    const wsPickerTrigger = buttons(dom, dialogs(dom)[0]).find((el) =>
      el.textContent.includes("Choose Workspaces"),
    );
    assert.ok(wsPickerTrigger);
    await act(async () => {
      dom.reactProps(wsPickerTrigger).onClick();
    });
    const archiveOption = dom
      .findAll(dom.container, (el) => el.getAttribute("role") === "option")
      .find((el) => el.textContent.includes("Archive"));
    assert.ok(archiveOption, "archived workspace is selectable");
    assert.match(archiveOption.textContent, /Archived · delivery paused/);
    await act(async () => {
      dom.reactProps(archiveOption).onClick();
    });
    await act(async () => {
      dom
        .reactProps(editForm())
        .onSubmit({ preventDefault() {}, currentTarget: editForm() });
    });
    await waitFor(
      () => posts.length === 1 && dialogs(dom).length === 0,
      "scoped org webhook created",
    );
    assert.deepEqual(posts[0].target_workspace_ids, [ws2Id]);

    // 4. Suspended org hides Create/Edit while keeping read & Delete; non-admin sees Admin access required.
    await act(async () => {
      currentOrg = makeOrg(orgAId, "Alpha Team", "owner", [ws1, ws2], true);
      setOrg(currentOrg);
    });
    assert.equal(button(dom, "Create webhook"), undefined);
    await openActionMenu(dom);
    assert.equal(button(dom, "Edit webhook"), undefined);
    assert.ok(button(dom, "Delete webhook"));

    await act(async () => {
      currentOrg = makeOrg(orgAId, "Alpha Team", "member", [ws1, ws2], false);
      setOrg(currentOrg);
    });
    assert.match(dom.container.textContent, /Admin access required/);
  } finally {
    await queryClient.cancelQueries();
    await flush(2);
    await act(() => root.unmount());
    queryClient.clear();
  }
});

test("Workspace Webhooks omit target_workspace_ids, never disclose Organization URLs, show archived delivery pause, and handle inheritance 409", async (t) => {
  const dom = createTestDom();
  installBrowserShims(dom);
  const wsArchived = makeWs(ws2Id, "Archive", "admin", "archived");
  const org = makeOrg(orgAId, "Alpha Team", "member", [wsArchived], false);
  let inherit = { inherit_org_webhooks: true };
  let inheritConflictOnce = true;
  const wsPatches = [];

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
      location: { origin: "https://owlspace.test" },
      fetch: async (request) => {
        const path = new URL(request.url).pathname;
        if (path.endsWith("/auth/session"))
          return Response.json(makeSession([org]));
        if (path.endsWith("/webhook-inheritance")) {
          if (request.method === "GET") return Response.json(inherit);
          if (request.method === "PUT") {
            const body = await request.json();
            if (inheritConflictOnce) {
              inheritConflictOnce = false;
              inherit = { inherit_org_webhooks: false };
              return Response.json({ code: "conflict" }, { status: 409 });
            }
            inherit = { inherit_org_webhooks: body.inherit_org_webhooks };
            return Response.json(inherit);
          }
        }
        if (
          path.endsWith(`/workspaces/${ws2Id}/webhooks`) &&
          request.method === "GET"
        ) {
          return Response.json({
            webhooks: [
              {
                id: "0194f320-7001-7000-8000-000000000000",
                organization_id: orgAId,
                workspace_id: ws2Id,
                target_workspace_ids: null,
                url: "https://hooks.example.test/ws-only",
                enabled: true,
                event_types: ["card.created"],
                revision: 1,
                created_at: "2026-12-27T00:00:00Z",
                updated_at: "2026-12-27T00:00:00Z",
              },
            ],
            event_types: ["card.created"],
          });
        }
        if (path.includes("/webhooks/") && request.method === "PATCH") {
          const body = await request.json();
          wsPatches.push(body);
          return Response.json({
            id: "0194f320-7001-7000-8000-000000000000",
            organization_id: orgAId,
            workspace_id: ws2Id,
            target_workspace_ids: null,
            url: "https://hooks.example.test/ws-only",
            enabled: body.enabled ?? true,
            event_types: body.event_types ?? ["card.created"],
            revision: 2,
            created_at: "2026-12-27T00:00:00Z",
            updated_at: "2026-12-27T00:00:00Z",
          });
        }
        return Response.json({});
      },
    },
    { dom },
  );

  const { queryClient, revalidateSession } = await vite.ssrLoadModule(
    "/src/api/session.ts",
  );
  await revalidateSession();
  const { Webhooks } = await vite.ssrLoadModule("/src/pages/Webhooks.tsx");

  try {
    await act(() =>
      root.render(
        h(
          QueryClientProvider,
          { client: queryClient },
          h(Webhooks, { org, workspace: wsArchived }),
        ),
      ),
    );
    await waitFor(
      () =>
        dom.container.textContent.includes(
          "https://hooks.example.test/ws-only",
        ),
      "workspace webhooks loaded",
    );
    assert.match(
      dom.container.textContent,
      /This Workspace is archived\. Outbound webhook deliveries are paused/,
    );
    assert.doesNotMatch(
      dom.container.textContent,
      /All workspaces that inherit settings/,
    );
    assert.doesNotMatch(
      dom.container.textContent,
      /hooks\.example\.test\/scoped/,
    );

    // Workspace edit dialog has NO Target Workspaces selector and omits target_workspace_ids on PATCH.
    await openActionMenu(dom);
    await act(async () => {
      dom.reactProps(button(dom, "Edit webhook")).onClick();
    });
    await waitFor(() => dialogs(dom).length === 1, "ws edit dialog");
    assert.doesNotMatch(dialogs(dom)[0].textContent, /Target Workspaces/);
    const form = dom.findAll(dialogs(dom)[0], (el) => el.tagName === "FORM")[0];
    await act(async () => {
      dom
        .reactProps(form)
        .onSubmit({ preventDefault() {}, currentTarget: form });
    });
    await waitFor(
      () => wsPatches.length === 1 && dialogs(dom).length === 0,
      "ws PATCH succeeded",
    );
    assert.equal(Object.hasOwn(wsPatches[0], "target_workspace_ids"), false);

    // Inheritance toggle handles 409 by refetching authoritative server state (false), then succeeds on toggle to true.
    const toggle = () =>
      dom.findAll(
        dom.container,
        (el) => el.tagName === "INPUT" && el.getAttribute("role") === "switch",
      )[0];
    assert.equal(toggle().checked, true);
    await act(async () => {
      dom.reactProps(toggle()).onChange({ target: { checked: false } });
    });
    await waitFor(
      () => toggle().checked === false,
      "inheritance 409 refetched server value false",
    );
    await act(async () => {
      dom.reactProps(toggle()).onChange({ target: { checked: true } });
    });
    await waitFor(
      () => toggle().checked === true,
      "inheritance updated to true",
    );
  } finally {
    await queryClient.cancelQueries();
    await flush(2);
    await act(() => root.unmount());
    queryClient.clear();
  }
});
