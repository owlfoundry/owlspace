import assert from "node:assert/strict";
import { test } from "node:test";
import { setImmediate, setTimeout as delay } from "node:timers/promises";
import { URL, URLSearchParams } from "node:url";
import { QueryClientProvider } from "@tanstack/react-query";
import { act, createElement as h, StrictMode, useState } from "react";
import { createMemoryRouter, RouterProvider } from "react-router";
import { lifecycleHarness } from "./lifecycle-harness.mjs";
import { createTestDom } from "./test-dom.mjs";

const button = (dom, predicate) =>
  dom.findAll(
    dom.container,
    (el) => el.tagName === "BUTTON" && predicate(el),
  )[0];
const named = (dom, text) => button(dom, (el) => el.textContent === text);
const { Response } = globalThis;
const turn = () => setImmediate();

// A changed command must reset completed and in-flight feedback, without
// changing what is copied or including the optional rendered prompt.
test("terminal copy feedback belongs to the displayed command", async (t) => {
  const dom = createTestDom();
  const writes = [];
  const navigator = {
    userAgent: "Document fixture",
    clipboard: {
      writeText: t.mock.fn((text) => {
        const write = Promise.withResolvers();
        writes.push({ ...write, text });
        return write.promise;
      }),
    },
  };
  const { vite, root } = await lifecycleHarness(t, { navigator }, { dom });
  const { CodeBlock } = await vite.ssrLoadModule(
    "/src/components/ui/Surface.tsx",
  );
  const render = (code) =>
    act(() =>
      root.render(h(CodeBlock, { code, prompt: true, language: "PowerShell" })),
    );
  const copy = () => dom.reactProps(named(dom, "Copy")).onClick();
  try {
    await render("first -AutoUpgrade");
    await act(() => {
      void copy();
    });
    assert.equal(writes[0].text, "first -AutoUpgrade");
    await act(() => {
      writes[0].resolve();
    });
    assert.ok(named(dom, "Copied"));
    await render("second");
    await act(() => {
      void copy();
    });
    await act(() => {
      writes[1].reject(new Error("denied"));
    });
    assert.ok(named(dom, "Copy failed"));
    await render("third");
    await act(() => {
      void copy();
    });
    await render("fourth");
    await act(() => {
      writes[2].resolve();
    });
    assert.ok(named(dom, "Copy"));
    const [pre] = dom.findAll(dom.container, (el) => el.tagName === "PRE");
    assert.equal(pre.getAttribute("dir"), "ltr");
    assert.match(pre.textContent, /fourth/);
  } finally {
    await act(() => root.unmount());
  }
});

test("the local wizard renders first, issues once per click, and discards a late receipt on close", async (t) => {
  const dom = createTestDom();
  const requests = [];
  const org = {
    organization_id: "10000000-0000-4000-8000-000000000011",
    role: "owner",
    workspaces: [],
  };
  const workspace = {
    workspace_id: "10000000-0000-4000-8000-000000000021",
    name: "Studio",
  };
  const capabilities = {
    auth_owlauth: false,
    cli_install: { source: "github", auto_upgrade: true },
  };
  const { vite, root } = await lifecycleHarness(
    t,
    {
      HTMLElement: dom.HTMLElement,
      navigator: {
        userAgent: "Document fixture",
        userAgentData: { platform: "Windows" },
        platform: "Linux",
      },
      fetch: async (request) => {
        const path = new URL(request.url).pathname;
        if (path.endsWith("/auth/session"))
          return Response.json({
            account_id: "operator",
            csrf_token: "fixture",
            organizations: [],
          });
        if (path.endsWith("/capabilities")) return Response.json(capabilities);
        if (path.includes("/machine-enrollments/")) {
          const setupId = path.split("/").pop();
          return Response.json({
            setup_id: setupId,
            expires_at: new Date(Date.now() + 60_000).toISOString(),
            redeemed_machine_id: null,
          });
        }
        assert.match(path, /\/machine-enrollments$/);
        const reply = Promise.withResolvers();
        requests.push({
          ...reply,
          body: await request.json(),
          signal: request.signal,
        });
        return reply.promise;
      },
    },
    { dom },
  );
  const { queryClient } = await vite.ssrLoadModule("/src/api/session.ts");
  const { AddMachine } = await vite.ssrLoadModule(
    "/src/pages/fleet/AddMachine.tsx",
  );
  const { useLocalEnrollment } = await vite.ssrLoadModule(
    "/src/pages/fleet/local-enrollment.ts",
  );
  queryClient.setQueryData(["capabilities", 0, true], capabilities);
  const refresh = t.mock.fn(async () => {});
  function Fixture() {
    const [open, setOpen] = useState(true);
    const enrollment = useLocalEnrollment("operator", org.organization_id);
    return open
      ? h(AddMachine, {
          org,
          workspace,
          initial: "local",
          enrollment,
          machines: [],
          machinesReady: true,
          refresh,
          close: () => {
            enrollment.reset();
            setOpen(false);
          },
        })
      : h("button", { onClick: () => setOpen(true) }, "Reopen");
  }
  try {
    await act(() =>
      root.render(
        h(
          StrictMode,
          null,
          h(QueryClientProvider, { client: queryClient }, h(Fixture)),
        ),
      ),
    );
    assert.match(
      dom.container.textContent,
      /Install OwlSpace CLI.*-AutoUpgrade/s,
    );
    assert.equal(requests.length, 0);
    await act(async () => {
      const click = dom.reactProps(named(dom, "Register device")).onClick;
      click();
      click();
      await turn();
    });
    assert.match(
      dom.container.textContent,
      /Preparing your registration command/,
    );
    assert.equal(requests.length, 1);
    assert.deepEqual(requests[0].body, {
      kind: "local_daemon",
      workspace_ids: [workspace.workspace_id],
    });
    await act(() =>
      dom
        .reactProps(
          button(dom, (el) => el.getAttribute("aria-label") === "Close dialog"),
        )
        .onClick(),
    );
    assert.equal(requests[0].signal.aborted, true);
    await act(async () => {
      requests[0].resolve(
        Response.json({
          setup_id: "20000000-0000-4000-8000-000000000001",
          code: "stale-fixture-code",
          expires_at: new Date(Date.now() + 60_000).toISOString(),
        }),
      );
      await turn();
    });
    assert.equal(refresh.mock.callCount(), 0);
    await act(() => dom.reactProps(named(dom, "Reopen")).onClick());
    assert.doesNotMatch(dom.container.textContent, /stale-fixture-code/);
    await act(async () => {
      dom.reactProps(named(dom, "Register device")).onClick();
      await turn();
    });
    assert.equal(requests.length, 2);
    await act(async () => {
      requests[1].resolve(
        Response.json({
          setup_id: "20000000-0000-4000-8000-000000000002",
          code: "new-fixture-code",
          expires_at: new Date(Date.now() + 60_000).toISOString(),
        }),
      );
      await turn();
    });
    assert.match(
      dom.container.textContent,
      /owlspace enroll .*new-fixture-code/,
    );
  } finally {
    await act(() => root.unmount());
    queryClient.clear();
  }
});

for (const result of ["attached", "unattached", "organization-only"]) {
  test(`the organization wizard follows the reissued scope via exact setup_id receipt: ${result}`, async (t) => {
    const dom = createTestDom();
    const orgId = "10000000-0000-4000-8000-000000000011";
    const a = "10000000-0000-4000-8000-000000000021";
    const b = "10000000-0000-4000-8000-000000000022";
    const machB = "10000000-0000-4000-8000-000000000032";
    const setupA = "20000000-0000-4000-8000-000000000011";
    const setupB = "20000000-0000-4000-8000-000000000012";
    const workspace = (workspace_id, name) => ({
      workspace_id,
      name,
      lifecycle: "active",
      effective_role: "member",
    });
    const org = {
      organization_id: orgId,
      role: "member",
      workspaces: [workspace(a, "Workspace A"), workspace(b, "Workspace B")],
    };
    const machine = (machine_id, name, workspace_ids) => ({
      machine_id,
      name,
      workspace_ids,
      kind: "local_daemon",
      owned_by_me: true,
      credential_active: true,
      observed_runtime_capabilities: {
        reported_at: "2026-12-27T00:00:00Z",
        harnesses: [
          {
            harness: "claude",
            version: "1.0.2",
            available_channels: ["headless-stream"],
          },
        ],
      },
    });
    let machines = [];
    const redeemedBySetup = new Map();
    const issued = [];
    const { vite, root } = await lifecycleHarness(
      t,
      {
        CSS: { supports: () => false },
        HTMLElement: dom.HTMLElement,
        navigator: { platform: "Linux" },
        fetch: async (request) => {
          const path = new URL(request.url).pathname;
          if (path.endsWith("/auth/session"))
            return Response.json({
              account_id: "operator",
              csrf_token: "fixture",
              organizations: [org],
            });
          if (path.endsWith("/capabilities"))
            return Response.json({ auth_owlauth: false });
          if (path.endsWith("/machines"))
            return Response.json(path.includes("/workspaces/") ? [] : machines);
          if (path.includes("/machine-enrollments/")) {
            const setupId = path.split("/").pop();
            return Response.json({
              setup_id: setupId,
              expires_at: new Date(Date.now() + 60_000).toISOString(),
              redeemed_machine_id: redeemedBySetup.get(setupId) ?? null,
            });
          }
          assert.match(path, /\/machine-enrollments$/);
          assert.equal(request.method, "POST");
          const { workspace_ids } = await request.json();
          issued.push(workspace_ids);
          const setup_id = issued.length === 1 ? setupA : setupB;
          return Response.json({
            setup_id,
            code: `fixture-code-${issued.length}`,
            expires_at: new Date(Date.now() + 60_000).toISOString(),
          });
        },
      },
      { dom },
    );
    const { queryClient } = await vite.ssrLoadModule("/src/api/session.ts");
    const { MachinesPage } = await vite.ssrLoadModule(
      "/src/pages/Machines.tsx",
    );
    const machinePath = "/organization/settings/machines";
    const router = createMemoryRouter(
      [
        {
          path: machinePath,
          element: h(MachinesPage, {
            org,
            account: "operator",
            tenancy: "single_organization",
          }),
        },
        { path: "/:workspace/agents", element: null },
      ],
      {
        initialEntries: [
          `${machinePath}?setup=local&workspace=${a}&return=agents`,
        ],
      },
    );
    const dialog = () =>
      dom.findAll(dom.container, (el) => el.tagName === "DIALOG")[0];
    const inDialog = (text) =>
      dom.findAll(
        dialog(),
        (el) => el.tagName === "BUTTON" && el.textContent === text,
      )[0];
    const click = (el) => {
      assert.ok(el, "expected a clickable control");
      return act(async () => {
        dom.reactProps(el).onClick();
        await delay(0);
      });
    };
    const registrationKey = ["organization-machines", orgId, false, "operator"];
    queryClient.setQueryData(registrationKey, machines);
    const redeemAndRefresh = async (setupId, row) => {
      machines = [...machines, row];
      redeemedBySetup.set(setupId, row.machine_id);
      await click(inDialog("Refresh status"));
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
      assert.deepEqual(issued, [], "opening a deep link does not issue a code");
      await click(inDialog("Register device"));
      assert.deepEqual(issued, [[a]]);
      assert.match(dialog().textContent, /fixture-code-1/);

      // While still unredeemed, changing workspace scope scrubs the prior code without auto-issuing.
      const orgOnly = result === "organization-only";
      await click(inDialog("Workspace A"));
      const [option] = dom.findAll(
        dialog(),
        (el) =>
          el.getAttribute("role") === "option" &&
          el.getAttribute("aria-label") ===
            (orgOnly ? "Organization only" : "Workspace B"),
      );
      await click(option);
      assert.deepEqual(
        issued,
        [[a]],
        "selecting a scope does not issue a code",
      );
      assert.doesNotMatch(
        dialog().textContent,
        /fixture-code-1|Runtime reported/,
      );
      assert.equal(inDialog("Add Agent"), undefined);
      assert.equal(inDialog("Attach to Workspace"), undefined);

      await click(inDialog("Register with this workspace scope"));
      assert.deepEqual(issued, [[a], orgOnly ? [] : [b]]);
      assert.match(dialog().textContent, /fixture-code-2/);
      await redeemAndRefresh(
        setupB,
        machine(machB, "Device B", result === "attached" ? [b] : []),
      );
      assert.match(dialog().textContent, /Device B.*Runtime reported/);
      assert.doesNotMatch(
        dialog().textContent,
        /fixture-code-2|Associate workspace/,
        "once redeemed, the issuance scope picker and one-time code must be removed",
      );
      if (orgOnly) {
        assert.equal(inDialog("Add Agent"), undefined);
        assert.match(dialog().textContent, /Organization only · Not attached/);
        assert.match(
          dialog().textContent,
          /Device registered in the organization only — not attached to any Workspace yet/,
        );
        assert.doesNotMatch(
          dialog().textContent,
          /ready to add an Agent|continue to add an Agent/i,
        );
        // Clicking Attach to Workspace routes to the SAME enrolled device's attachment review without reissuing.
        await click(inDialog("Attach to Workspace"));
        assert.deepEqual(
          issued,
          [[a], []],
          "routing to workspace attachment must never reissue a new enrollment code",
        );
        assert.equal(router.state.location.pathname, machinePath);
        assert.deepEqual(
          Object.fromEntries(new URLSearchParams(router.state.location.search)),
          { machine: machB, workspace: a, return: "agents" },
        );
        return;
      }
      if (result === "attached") {
        assert.equal(inDialog("Attach to Workspace"), undefined);
        await click(inDialog("Add Agent"));
        assert.equal(router.state.location.pathname, `/${b}/agents`);
        assert.deepEqual(
          Object.fromEntries(new URLSearchParams(router.state.location.search)),
          { machine: machB, add: "1" },
        );
      } else {
        assert.equal(inDialog("Add Agent"), undefined);
        await click(inDialog("Attach to Workspace"));
        assert.equal(router.state.location.pathname, machinePath);
        assert.deepEqual(
          Object.fromEntries(new URLSearchParams(router.state.location.search)),
          { machine: machB, workspace: b, return: "agents" },
        );
      }
    } finally {
      await act(() => root.unmount());
      router.dispose();
      queryClient.clear();
    }
  });
}

test("concurrent A/B out-of-order receipts, account switch, and 404 revocation never cross-bind or leak one-time codes", async (t) => {
  const dom = createTestDom();
  const orgId = "10000000-0000-4000-8000-000000000011";
  const wsA = "10000000-0000-4000-8000-000000000021";
  const wsB = "10000000-0000-4000-8000-000000000022";
  const machA = "10000000-0000-4000-8000-000000000031";
  const machB = "10000000-0000-4000-8000-000000000032";
  const setupA = "20000000-0000-4000-8000-000000000021";
  const setupB = "20000000-0000-4000-8000-000000000022";
  const org = {
    organization_id: orgId,
    role: "owner",
    workspaces: [
      {
        workspace_id: wsA,
        name: "Alpha",
        lifecycle: "active",
        effective_role: "admin",
      },
      {
        workspace_id: wsB,
        name: "Beta",
        lifecycle: "active",
        effective_role: "admin",
      },
    ],
  };

  let issueCount = 0;
  const pendingReceipts = new Map();
  let return404ForSetupB = false;

  const { vite, root } = await lifecycleHarness(
    t,
    {
      CSS: { supports: () => false },
      HTMLElement: dom.HTMLElement,
      navigator: { platform: "Linux" },
      fetch: async (request) => {
        const path = new URL(request.url).pathname;
        if (path.endsWith("/auth/session"))
          return Response.json({
            account_id: "acct-1",
            csrf_token: "fixture",
            organizations: [org],
          });
        if (path.endsWith("/capabilities"))
          return Response.json({ auth_owlauth: false });
        if (path.endsWith("/machine-enrollments")) {
          issueCount += 1;
          const setup_id = issueCount === 1 ? setupA : setupB;
          return Response.json({
            setup_id,
            code: `owls_enr_secret_${issueCount}`,
            expires_at: new Date(Date.now() + 60_000).toISOString(),
          });
        }
        if (path.includes("/machine-enrollments/")) {
          const setupId = path.split("/").pop();
          if (setupId === setupB && return404ForSetupB) {
            return new Response("Not Found", { status: 404 });
          }
          const deferred = Promise.withResolvers();
          pendingReceipts.set(setupId, {
            ...deferred,
            signal: request.signal,
          });
          return deferred.promise;
        }
        return Response.json([]);
      },
    },
    { dom },
  );
  const { queryClient } = await vite.ssrLoadModule("/src/api/session.ts");
  const { AddMachine } = await vite.ssrLoadModule(
    "/src/pages/fleet/AddMachine.tsx",
  );
  const { useLocalEnrollment } = await vite.ssrLoadModule(
    "/src/pages/fleet/local-enrollment.ts",
  );
  queryClient.setQueryData(["capabilities", 0, true], { auth_owlauth: false });

  let setAccountExternal;
  function Fixture() {
    const [account, setAccount] = useState("acct-1");
    setAccountExternal = setAccount;
    const enrollment = useLocalEnrollment(account, orgId);
    // Device B is ALREADY in the machines list before Setup A is redeemed!
    return h(AddMachine, {
      org,
      workspace: org.workspaces[0],
      initial: "local",
      chooseWorkspace: true,
      enrollment,
      machines: [
        {
          id: machB,
          name: "Concurrent Device B",
          attached: true,
          credentialActive: true,
          reported: true,
          runtimes: [
            { harness: "claude", availableChannels: ["headless-stream"] },
          ],
        },
        {
          id: machA,
          name: "Target Device A",
          attached: true,
          credentialActive: true,
          reported: true,
          runtimes: [],
        },
      ],
      refresh: async () => {},
      close: () => enrollment.reset(),
    });
  }

  try {
    await act(() =>
      root.render(h(QueryClientProvider, { client: queryClient }, h(Fixture))),
    );
    // Issue Setup A; Device B is already in machines list, yet Setup A MUST stay waiting!
    await act(async () => {
      dom.reactProps(named(dom, "Register device")).onClick();
      await turn();
    });
    assert.match(dom.container.textContent, /owls_enr_secret_1/);
    assert.match(dom.container.textContent, /Waiting for device to register/);
    assert.doesNotMatch(dom.container.textContent, /Concurrent Device B/);

    // Start receipt check for Setup A (leaves request in flight).
    await act(async () => {
      dom.reactProps(named(dom, "Refresh status")).onClick();
      await turn();
    });
    const inflightA = pendingReceipts.get(setupA);
    assert.ok(inflightA, "setup A receipt check should be in flight");

    // Switch workspace to Beta WITHOUT issuing Setup B yet:
    // Setup A's in-flight receipt check must abort immediately and scrub code A.
    await act(async () => {
      dom.reactProps(named(dom, "Alpha")).onClick();
      await turn();
    });
    const [betaOption] = dom.findAll(
      dom.container,
      (el) =>
        el.getAttribute("role") === "option" &&
        el.getAttribute("aria-label") === "Beta",
    );
    await act(async () => {
      dom.reactProps(betaOption).onClick();
      await turn();
    });
    assert.equal(
      inflightA.signal.aborted,
      true,
      "switching workspace must immediately abort Setup A's in-flight receipt check",
    );
    assert.equal(
      issueCount,
      1,
      "switching workspace must not auto-issue a new enrollment code",
    );
    assert.doesNotMatch(
      dom.container.textContent,
      /owls_enr_secret_1/,
      "switching workspace must immediately scrub Setup A's one-time code",
    );

    // Resolve stale Setup A late with machA while Beta has NOT issued: MUST NOT bind!
    await act(async () => {
      inflightA.resolve(
        Response.json({
          setup_id: setupA,
          expires_at: new Date(Date.now() + 60_000).toISOString(),
          redeemed_machine_id: machA,
        }),
      );
      await turn();
    });
    assert.doesNotMatch(dom.container.textContent, /Target Device A/);

    // Switch back A -> B -> A without issuing: old code A and late machA MUST NOT reappear.
    await act(async () => {
      dom.reactProps(named(dom, "Beta")).onClick();
      await turn();
    });
    const [alphaOption] = dom.findAll(
      dom.container,
      (el) =>
        el.getAttribute("role") === "option" &&
        el.getAttribute("aria-label") === "Alpha",
    );
    await act(async () => {
      dom.reactProps(alphaOption).onClick();
      await turn();
    });
    assert.doesNotMatch(
      dom.container.textContent,
      /owls_enr_secret_1|Target Device A/,
      "A -> B -> A must never revive a cleared one-time code or stale receipt",
    );

    // Switch to Beta and explicitly issue Setup B.
    await act(async () => {
      dom.reactProps(named(dom, "Alpha")).onClick();
      await turn();
    });
    const [betaAgain] = dom.findAll(
      dom.container,
      (el) =>
        el.getAttribute("role") === "option" &&
        el.getAttribute("aria-label") === "Beta",
    );
    await act(async () => {
      dom.reactProps(betaAgain).onClick();
      await turn();
    });
    await act(async () => {
      dom
        .reactProps(named(dom, "Register with this workspace scope"))
        .onClick();
      await turn();
    });
    assert.match(dom.container.textContent, /owls_enr_secret_2/);
    assert.doesNotMatch(dom.container.textContent, /Target Device A/);

    // Receipt 404 (expired/revoked/retired) on Setup B stops tracking and scrubs the one-time code.
    return404ForSetupB = true;
    await act(async () => {
      dom.reactProps(named(dom, "Refresh status")).onClick();
      await turn();
    });
    assert.doesNotMatch(dom.container.textContent, /owls_enr_secret_2/);
    assert.match(
      dom.container.textContent,
      /This registration command is no longer active/,
    );
    assert.ok(named(dom, "Retry"), "404 recovery must offer Retry");

    // Account switch resets all in-memory issuance state cleanly.
    return404ForSetupB = false;
    await act(async () => {
      dom.reactProps(named(dom, "Retry")).onClick();
      await turn();
    });
    assert.match(dom.container.textContent, /owls_enr_secret_3/);
    await act(async () => {
      setAccountExternal("acct-2");
      await turn();
    });
    assert.doesNotMatch(dom.container.textContent, /owls_enr_secret_3/);
  } finally {
    await act(() => root.unmount());
    queryClient.clear();
  }
});

test("RegisterAgent enforces explicit grants, scrubs expired/connected codes, separates online vs runtime vs reply readiness, and opens DM only on user click without auto-sending", async (t) => {
  const dom = createTestDom();
  const orgId = "10000000-0000-4000-8000-000000000011";
  const wsId = "10000000-0000-4000-8000-000000000021";
  const machineId = "10000000-0000-4000-8000-000000000031";
  const agentId = "10000000-0000-4000-8000-000000000041";
  const dmId = "10000000-0000-4000-8000-000000000051";

  const registerPayloads = [];
  let connectCodeCalls = 0;
  let dmPutCalls = 0;
  let messagePostCalls = 0;

  let currentAgent = {
    agent_id: agentId,
    name: "Repo Reviewer",
    credential_active: false,
    presence: "offline",
    response_eligible: false,
    dispatch_eligible: false,
    owner_can_write: true,
    delivery_purposes: ["attention"],
    desired_runtime_config: null,
    observed_runtime_state: null,
  };

  let currentAgents = [currentAgent];

  class TestFormData extends globalThis.FormData {
    constructor(form) {
      super();
      if (form) {
        for (const el of dom.findAll(
          form,
          (node) => node.tagName === "INPUT" || node.tagName === "SELECT",
        )) {
          const fieldName = el.name || el.getAttribute("name");
          if (!fieldName) continue;
          const type = el.type || el.getAttribute("type");
          const props = dom.reactProps(el);
          if (type === "checkbox") {
            const checked =
              el.checked !== undefined
                ? el.checked
                : Boolean(props?.checked ?? props?.defaultChecked);
            if (checked) this.append(fieldName, el.value ?? props?.value ?? "");
          } else {
            const value =
              el.value !== undefined
                ? el.value
                : (props?.value ?? props?.defaultValue ?? "");
            this.append(fieldName, String(value));
          }
        }
      }
    }
  }

  const { vite, root } = await lifecycleHarness(
    t,
    {
      FormData: TestFormData,
      HTMLElement: dom.HTMLElement,
      navigator: { platform: "Linux" },
      fetch: async (request) => {
        const path = new URL(request.url).pathname;
        if (path.endsWith("/auth/session"))
          return Response.json({
            account_id: "operator",
            csrf_token: "fixture",
            organizations: [],
          });
        if (path.endsWith("/agents/connect-code")) {
          const body = await request.json();
          registerPayloads.push(body);
          connectCodeCalls += 1;
          return Response.json({
            agent_id: agentId,
            code: "owls_aconn_initial_secret",
            expires_at: new Date(Date.now() + 60_000).toISOString(),
          });
        }
        if (path.endsWith(`/agents/${agentId}/connect-code`)) {
          connectCodeCalls += 1;
          return Response.json({
            agent_id: agentId,
            code: "owls_aconn_regenerated_secret",
            expires_at: new Date(Date.now() + 60_000).toISOString(),
          });
        }
        if (path.endsWith(`/machines/${machineId}`)) {
          return Response.json({
            machine: {
              machine_id: machineId,
              organization_id: orgId,
              name: "Studio MacBook",
              kind: "local_daemon",
              owned_by_me: true,
              credential_active: true,
              workspace_ids: [wsId],
            },
            agents: currentAgents,
          });
        }
        if (
          path.endsWith(`/agent-dms/${agentId}`) &&
          request.method === "PUT"
        ) {
          dmPutCalls += 1;
          return Response.json({ id: dmId });
        }
        if (path.includes("/messages") && request.method === "POST") {
          messagePostCalls += 1;
          return Response.json({});
        }
        return Response.json([]);
      },
    },
    { dom },
  );

  const { queryClient } = await vite.ssrLoadModule("/src/api/session.ts");
  const { RegisterAgent } = await vite.ssrLoadModule(
    "/src/pages/fleet/Agents.tsx",
  );
  const { AgentMessage } = await vite.ssrLoadModule(
    "/src/pages/fleet/AgentMessage.tsx",
  );
  const { WorkspaceProjection } = await vite.ssrLoadModule(
    "/src/shell/WorkspaceProjection.ts",
  );

  const scope = { org: orgId, workspace: wsId };
  const observed = {
    reported_at: "2026-12-27T00:00:00Z",
    harnesses: [{ harness: "codex", version: "0.2.0", available_channels: [] }],
  };

  const router = createMemoryRouter(
    [
      {
        path: "/ws/agents",
        element: h(
          WorkspaceProjection.Provider,
          {
            value: {
              interruptedAt: 0,
              channels: {
                data: [],
                isSuccess: true,
                error: null,
                refetch: async () => {},
              },
              people: {
                roster: [],
                agents: [],
                fleet: [],
                fleetPending: false,
                fleetError: null,
              },
            },
          },
          h(RegisterAgent, {
            path: { ...scope, machine: machineId },
            machine: "Studio MacBook",
            workspaceName: "Studio",
            observed,
            close: () => {},
            refresh: () => {},
            nextSteps: (_id, liveAgent, grantedPermissions) =>
              liveAgent &&
              (grantedPermissions === undefined ||
                grantedPermissions.includes("read"))
                ? h(AgentMessage, {
                    scope,
                    account: "operator",
                    agent: liveAgent,
                    destination: "/ws/dms",
                    readOnly: false,
                    buttonVariant: "primary",
                    offlineQueueLabel: true,
                    nextStep: true,
                    refresh: async () => {},
                  })
                : null,
          }),
        ),
      },
      { path: "/ws/dms/:channelId", element: h("div", null, "DM Thread") },
    ],
    { initialEntries: ["/ws/agents"] },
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

    // 1. Confirms Device + Workspace mount, shows unverified channel with qualify guidance (no auto exercise-turn).
    assert.match(
      dom.container.textContent,
      /Register an Agent on Studio MacBook in workspace Studio/,
    );
    assert.match(dom.container.textContent, /No verified connection method/);
    assert.match(
      dom.container.textContent,
      /owlspace integrate qualify --harness codex/,
    );

    // 2. Explicit grants: NO permission is checked by default; verify empty, read-only, and read+write payloads.
    const permissionCheckboxes = () =>
      dom.findAll(
        dom.container,
        (el) =>
          el.tagName === "INPUT" &&
          (el.type === "checkbox" || el.getAttribute("type") === "checkbox") &&
          (el.name === "permissions" ||
            el.getAttribute("name") === "permissions"),
      );
    for (const box of permissionCheckboxes()) {
      const props = dom.reactProps(box);
      assert.equal(
        Boolean(box.checked ?? props?.checked ?? props?.defaultChecked),
        false,
        "no Agent permission may be checked by default",
      );
    }

    // Verify the primary submit button lives in the fixed dialog footer and targets the form.
    const form = dom.findAll(dom.container, (el) => el.tagName === "FORM")[0];
    const footer = dom.findAll(
      dom.container,
      (el) => el.tagName === "FOOTER",
    )[0];
    assert.ok(footer, "RegisterAgent dialog should render a fixed footer");
    const submitBtn = dom.findAll(
      footer,
      (el) => el.tagName === "BUTTON" && el.getAttribute("type") === "submit",
    )[0];
    assert.ok(
      submitBtn,
      "submit button should live in the fixed dialog footer",
    );
    assert.equal(submitBtn.getAttribute("form"), form.getAttribute("id"));

    // Explicitly check Read + Write so the Agent can legitimately become response_eligible on real Core.
    const nameInput = dom.findAll(
      dom.container,
      (el) =>
        el.tagName === "INPUT" &&
        (el.name === "name" || el.getAttribute("name") === "name"),
    )[0];
    nameInput.value = "Repo Reviewer";
    for (const val of ["read", "write"]) {
      const box = dom.findAll(
        dom.container,
        (el) =>
          el.tagName === "INPUT" &&
          (el.value === val || el.getAttribute("value") === val),
      )[0];
      box.checked = true;
    }
    await act(async () => {
      dom.reactProps(form).onSubmit({
        preventDefault() {},
        currentTarget: form,
      });
      await turn();
    });
    assert.equal(registerPayloads.length, 1);
    assert.deepEqual(registerPayloads[0].permissions, ["read", "write"]);
    assert.equal(connectCodeCalls, 1);
    assert.match(dom.container.textContent, /owls_aconn_initial_secret/);
    assert.equal(dmPutCalls, 0);
    assert.equal(messagePostCalls, 0);

    // 3. Connected + Offline -> scrubs one-time code, shows offline recovery steps & offline-queue DM button!
    currentAgent = {
      ...currentAgent,
      credential_active: true,
      presence: "offline",
      dm_eligible: true,
      response_eligible: true,
      observed_runtime_state: {
        config_source: "local_override",
        effective: { harness: "claude", channel: "headless-stream" },
        reported_at: "2026-12-27T00:00:00Z",
      },
    };
    currentAgents = [currentAgent];
    await act(async () => {
      dom.reactProps(named(dom, "Refresh status")).onClick();
      await turn();
    });
    assert.doesNotMatch(dom.container.textContent, /owls_aconn_initial_secret/);
    assert.match(dom.container.textContent, /Last reported: Claude Code/);
    assert.doesNotMatch(dom.container.textContent, /Can reply/);
    assert.match(dom.container.textContent, /owlspace daemon status/);
    assert.match(dom.container.textContent, /Message · Queues until online/);
    assert.equal(dmPutCalls, 0);
    assert.equal(messagePostCalls, 0);

    // 3b. Connected + Unknown presence with historical runtime must NOT claim live readiness or offline queue.
    currentAgent = {
      ...currentAgent,
      presence: "unknown",
    };
    currentAgents = [currentAgent];
    await act(async () => {
      dom.reactProps(named(dom, "Refresh status")).onClick();
      await turn();
    });
    assert.match(
      dom.container.textContent,
      /device presence is currently unknown/,
    );
    assert.doesNotMatch(
      dom.container.textContent,
      /Can reply|Message · Queues until online/,
    );
    assert.ok(named(dom, "Message agent"));

    // 4. Connected + Online WITHOUT observed runtime & response_eligible=false:
    //    must show neutral eligibility guidance (not assume missing Write) and never emit <harness-id>.
    currentAgent = {
      ...currentAgent,
      credential_active: true,
      presence: "online",
      response_eligible: false,
      owner_can_write: true,
      delivery_purposes: ["attention"],
      observed_runtime_state: null,
    };
    currentAgents = [currentAgent];
    await act(async () => {
      dom.reactProps(named(dom, "Refresh status")).onClick();
      await turn();
    });
    assert.match(dom.container.textContent, /No runtime reported/);
    assert.match(dom.container.textContent, /Not eligible to reply/);
    assert.match(
      dom.container.textContent,
      /Check its Read and Write permissions, your Workspace write access, and Machine dispatch group grants/,
    );
    assert.doesNotMatch(
      dom.container.textContent,
      /Can reply|Verify channel|<harness-id>/,
    );
    assert.equal(dmPutCalls, 0);
    assert.equal(messagePostCalls, 0);

    // 4b. owner_can_write=false with observed runtime must NOT fall through to Can reply!
    currentAgent = {
      ...currentAgent,
      response_eligible: false,
      owner_can_write: false,
      delivery_purposes: ["attention"],
      observed_runtime_state: {
        config_source: "local_override",
        effective: { harness: "claude", channel: "headless-stream" },
        reported_at: "2026-12-27T00:00:03Z",
      },
    };
    currentAgents = [currentAgent];
    await act(async () => {
      dom.reactProps(named(dom, "Refresh status")).onClick();
      await turn();
    });
    assert.match(dom.container.textContent, /Agent owner lacks write access/);
    assert.doesNotMatch(
      dom.container.textContent,
      /Can reply|Connected and eligible to reply/,
    );

    // 4c. Missing attention capability with observed runtime must NOT fall through to Can reply!
    currentAgent = {
      ...currentAgent,
      response_eligible: false,
      owner_can_write: true,
      delivery_purposes: ["work", "automation"],
    };
    currentAgents = [currentAgent];
    await act(async () => {
      dom.reactProps(named(dom, "Refresh status")).onClick();
      await turn();
    });
    assert.match(
      dom.container.textContent,
      /not configured for automatic replies/,
    );
    assert.doesNotMatch(
      dom.container.textContent,
      /Can reply|Connected and eligible to reply/,
    );

    // 5. Online + observed runtime + response_eligible=true -> shows Can reply, still 0 auto-sent messages.
    currentAgent = {
      ...currentAgent,
      response_eligible: true,
      owner_can_write: true,
      delivery_purposes: ["attention"],
      observed_runtime_state: {
        config_source: "local_override",
        effective: { harness: "claude", channel: "headless-stream" },
        reported_at: "2026-12-27T00:00:05Z",
      },
    };
    currentAgents = [currentAgent];
    await act(async () => {
      dom.reactProps(named(dom, "Refresh status")).onClick();
      await turn();
    });
    assert.match(dom.container.textContent, /Claude Code · headless-stream/);
    assert.match(dom.container.textContent, /Can reply/);
    assert.equal(dmPutCalls, 0);
    assert.equal(messagePostCalls, 0);

    // 6. User explicitly clicks Message agent -> opens DM via PUT, navigates, 0 auto-sent messages.
    await act(async () => {
      dom.reactProps(named(dom, "Message agent")).onClick();
      await turn();
    });
    assert.equal(dmPutCalls, 1);
    assert.equal(messagePostCalls, 0);
    assert.equal(router.state.location.pathname, `/ws/dms/${dmId}`);
  } finally {
    await act(() => root.unmount());
    router.dispose();
    queryClient.clear();
  }
});

test("RegisterAgent sends exact read-only and read+write payloads and handles post-activation revocation/removal without reverting to waiting", async (t) => {
  const dom = createTestDom();
  const orgId = "10000000-0000-4000-8000-000000000011";
  const wsId = "10000000-0000-4000-8000-000000000021";
  const machineId = "10000000-0000-4000-8000-000000000031";
  const agentId = "10000000-0000-4000-8000-000000000042";

  const registerPayloads = [];
  let bindingAgents = [
    {
      agent_id: agentId,
      name: "Explicit Agent",
      credential_active: false,
      presence: "offline",
      response_eligible: false,
      dispatch_eligible: false,
      owner_can_write: true,
      delivery_purposes: ["attention"],
      desired_runtime_config: null,
      observed_runtime_state: null,
    },
  ];

  class TestFormData extends globalThis.FormData {
    constructor(form) {
      super();
      if (form) {
        for (const el of dom.findAll(
          form,
          (node) => node.tagName === "INPUT" || node.tagName === "SELECT",
        )) {
          const fieldName = el.name || el.getAttribute("name");
          if (!fieldName) continue;
          const type = el.type || el.getAttribute("type");
          const props = dom.reactProps(el);
          if (type === "checkbox") {
            const checked =
              el.checked !== undefined
                ? el.checked
                : Boolean(props?.checked ?? props?.defaultChecked);
            if (checked) this.append(fieldName, el.value ?? props?.value ?? "");
          } else {
            this.append(fieldName, String(el.value ?? ""));
          }
        }
      }
    }
  }

  const { vite, root } = await lifecycleHarness(
    t,
    {
      FormData: TestFormData,
      HTMLElement: dom.HTMLElement,
      navigator: { platform: "Linux" },
      fetch: async (request) => {
        const path = new URL(request.url).pathname;
        if (path.endsWith("/auth/session"))
          return Response.json({
            account_id: "operator",
            csrf_token: "fixture",
            organizations: [],
          });
        if (path.endsWith("/agents/connect-code")) {
          registerPayloads.push(await request.json());
          return Response.json({
            agent_id: agentId,
            code: `owls_aconn_secret_${registerPayloads.length}`,
            expires_at: new Date(Date.now() + 60_000).toISOString(),
          });
        }
        if (path.endsWith(`/agents/${agentId}/connect-code`)) {
          return Response.json({
            agent_id: agentId,
            code: "owls_aconn_recovered_after_revoke",
            expires_at: new Date(Date.now() + 60_000).toISOString(),
          });
        }
        if (path.endsWith(`/machines/${machineId}`)) {
          return Response.json({
            machine: {
              machine_id: machineId,
              organization_id: orgId,
              name: "Studio MacBook",
              kind: "local_daemon",
              owned_by_me: true,
              credential_active: true,
              workspace_ids: [wsId],
            },
            agents: bindingAgents,
          });
        }
        return Response.json([]);
      },
    },
    { dom },
  );

  const { queryClient } = await vite.ssrLoadModule("/src/api/session.ts");
  const { RegisterAgent } = await vite.ssrLoadModule(
    "/src/pages/fleet/Agents.tsx",
  );

  const renderFreshForm = (key) =>
    act(() =>
      root.render(
        h(
          QueryClientProvider,
          { client: queryClient },
          h(RegisterAgent, {
            key,
            path: { org: orgId, workspace: wsId, machine: machineId },
            machine: "Studio MacBook",
            workspaceName: "Studio",
            observed: { reported_at: "2026-12-27T00:00:00Z", harnesses: [] },
            close: () => {},
            refresh: () => {},
          }),
        ),
      ),
    );

  try {
    // 1. Read-only explicit selection sends ["read"].
    await renderFreshForm("read-only");
    const name1 = dom.findAll(
      dom.container,
      (el) =>
        el.tagName === "INPUT" &&
        (el.name === "name" || el.getAttribute("name") === "name"),
    )[0];
    name1.value = "Observer";
    const readBox1 = dom.findAll(
      dom.container,
      (el) =>
        el.tagName === "INPUT" &&
        (el.value === "read" || el.getAttribute("value") === "read"),
    )[0];
    readBox1.checked = true;
    const connectDialog = dom.findAll(
      dom.container,
      (el) => el.tagName === "DIALOG",
    )[0];
    const form1 = dom.findAll(connectDialog, (el) => el.tagName === "FORM")[0];
    await act(async () => {
      dom.reactProps(form1).onSubmit({
        preventDefault() {},
        currentTarget: form1,
      });
      await turn();
    });
    assert.deepEqual(registerPayloads[0].permissions, ["read"]);

    // 2. Explicit Read + Write selection sends ["read", "write"].
    await renderFreshForm("read-write");
    const name2 = dom.findAll(
      dom.container,
      (el) =>
        el.tagName === "INPUT" &&
        (el.name === "name" || el.getAttribute("name") === "name"),
    )[0];
    name2.value = "Responder";
    for (const val of ["read", "write"]) {
      const box = dom.findAll(
        dom.container,
        (el) =>
          el.tagName === "INPUT" &&
          (el.value === val || el.getAttribute("value") === val),
      )[0];
      box.checked = true;
    }
    const form2 = dom.findAll(dom.container, (el) => el.tagName === "FORM")[0];
    await act(async () => {
      dom.reactProps(form2).onSubmit({
        preventDefault() {},
        currentTarget: form2,
      });
      await turn();
    });
    assert.deepEqual(registerPayloads[1].permissions, ["read", "write"]);

    // 3. Activate credential (code scrubbed), then revoke credential -> must show revoked recovery, NOT code-less waiting.
    bindingAgents = [
      {
        ...bindingAgents[0],
        credential_active: true,
        presence: "online",
        response_eligible: true,
        observed_runtime_state: null,
      },
    ];
    await act(async () => {
      dom.reactProps(named(dom, "Refresh status")).onClick();
      await turn();
    });
    assert.doesNotMatch(dom.container.textContent, /owls_aconn_secret_2/);
    // Unknown harness + online + no reported runtime must guide discover, NEVER emit <harness-id>!
    assert.match(dom.container.textContent, /owlspace integrate discover/);
    assert.doesNotMatch(dom.container.textContent, /<harness-id>/);

    // Revoke credential:
    bindingAgents = [
      {
        ...bindingAgents[0],
        credential_active: false,
        presence: "offline",
        response_eligible: false,
      },
    ];
    await act(async () => {
      dom.reactProps(named(dom, "Refresh status")).onClick();
      await turn();
    });
    assert.match(dom.container.textContent, /credential was deactivated/i);
    assert.doesNotMatch(
      dom.container.textContent,
      /Waiting for runtime to connect/,
    );
    assert.ok(named(dom, "Generate new command"));

    // 4. Regenerate and then remove Agent from successful binding snapshot -> must show removed, NOT waiting.
    await act(async () => {
      dom.reactProps(named(dom, "Generate new command")).onClick();
      await turn();
    });
    assert.match(
      dom.container.textContent,
      /owls_aconn_recovered_after_revoke/,
    );
    bindingAgents = [];
    await act(async () => {
      dom.reactProps(named(dom, "Refresh status")).onClick();
      await turn();
    });
    assert.match(
      dom.container.textContent,
      /no longer present on the device or workspace/i,
    );
    assert.doesNotMatch(
      dom.container.textContent,
      /Waiting for runtime to connect|owls_aconn_recovered_after_revoke/,
    );
    assert.equal(named(dom, "Generate new command"), undefined);
  } finally {
    await act(() => root.unmount());
    queryClient.clear();
  }
});

test("AddMachine empty runtime report stays neutral with discover steps, and expired Agent connect code regenerates without re-registering", async (t) => {
  const dom = createTestDom();
  const orgId = "10000000-0000-4000-8000-000000000011";
  const wsId = "10000000-0000-4000-8000-000000000021";
  const machId = "10000000-0000-4000-8000-000000000031";
  const setupId = "20000000-0000-4000-8000-000000000099";
  const agentId = "10000000-0000-4000-8000-000000000049";
  const org = {
    organization_id: orgId,
    role: "owner",
    workspaces: [
      {
        workspace_id: wsId,
        name: "Studio",
        lifecycle: "active",
        effective_role: "admin",
      },
    ],
  };

  let registerCalls = 0;
  let regenerateCalls = 0;

  class TestFormData extends globalThis.FormData {
    constructor(form) {
      super();
      if (form) {
        for (const el of dom.findAll(
          form,
          (node) => node.tagName === "INPUT",
        )) {
          const fieldName = el.name || el.getAttribute("name");
          if (!fieldName) continue;
          const type = el.type || el.getAttribute("type");
          const props = dom.reactProps(el);
          if (type === "checkbox") {
            if (el.checked ?? props?.defaultChecked)
              this.append(fieldName, el.value ?? props?.value ?? "");
          } else {
            this.append(fieldName, String(el.value ?? ""));
          }
        }
      }
    }
  }

  const { vite, root } = await lifecycleHarness(
    t,
    {
      FormData: TestFormData,
      HTMLElement: dom.HTMLElement,
      navigator: { platform: "Linux" },
      fetch: async (request) => {
        const path = new URL(request.url).pathname;
        if (path.endsWith("/auth/session"))
          return Response.json({
            account_id: "operator",
            csrf_token: "fixture",
            organizations: [org],
          });
        if (path.endsWith("/capabilities"))
          return Response.json({ auth_owlauth: false });
        if (path.endsWith("/machine-enrollments")) {
          return Response.json({
            setup_id: setupId,
            code: "owls_enr_empty_report",
            expires_at: new Date(Date.now() + 60_000).toISOString(),
          });
        }
        if (path.endsWith(`/machine-enrollments/${setupId}`)) {
          return Response.json({
            setup_id: setupId,
            expires_at: new Date(Date.now() + 60_000).toISOString(),
            redeemed_machine_id: machId,
          });
        }
        if (path.endsWith("/agents/connect-code")) {
          registerCalls += 1;
          return Response.json({
            agent_id: agentId,
            code: "owls_aconn_expired_soon",
            expires_at: new Date(Date.now() - 1_000).toISOString(),
          });
        }
        if (path.endsWith(`/agents/${agentId}/connect-code`)) {
          regenerateCalls += 1;
          return Response.json({
            agent_id: agentId,
            code: "owls_aconn_fresh_recovery",
            expires_at: new Date(Date.now() + 60_000).toISOString(),
          });
        }
        if (path.endsWith(`/machines/${machId}`)) {
          return Response.json({
            machine: {
              machine_id: machId,
              organization_id: orgId,
              name: "Bare Linux Box",
              kind: "local_daemon",
              owned_by_me: true,
              credential_active: true,
              workspace_ids: [wsId],
            },
            agents: [
              {
                agent_id: agentId,
                name: "Recovery Agent",
                credential_active: false,
                presence: "offline",
                response_eligible: false,
                dispatch_eligible: false,
                owner_can_write: true,
                delivery_purposes: ["attention"],
              },
            ],
          });
        }
        return Response.json([]);
      },
    },
    { dom },
  );

  const { queryClient } = await vite.ssrLoadModule("/src/api/session.ts");
  const { AddMachine } = await vite.ssrLoadModule(
    "/src/pages/fleet/AddMachine.tsx",
  );
  const { useLocalEnrollment } = await vite.ssrLoadModule(
    "/src/pages/fleet/local-enrollment.ts",
  );
  const { RegisterAgent } = await vite.ssrLoadModule(
    "/src/pages/fleet/Agents.tsx",
  );
  queryClient.setQueryData(["capabilities", 0, true], { auth_owlauth: false });

  function EmptyReportHost() {
    const enrollment = useLocalEnrollment("operator", orgId);
    return h(AddMachine, {
      org,
      workspace: org.workspaces[0],
      initial: "local",
      enrollment,
      machines: [
        {
          id: machId,
          name: "Bare Linux Box",
          attached: true,
          credentialActive: true,
          reported: true,
          runtimes: [],
        },
      ],
      refresh: async () => {},
      addAgent: () => {},
      close: () => enrollment.reset(),
    });
  }

  try {
    // Part 1: Empty runtime report stays neutral, provides discover/daemon commands, and keeps Add Agent reachable.
    await act(() =>
      root.render(
        h(QueryClientProvider, { client: queryClient }, h(EmptyReportHost)),
      ),
    );
    await act(async () => {
      dom.reactProps(named(dom, "Register device")).onClick();
      await turn();
    });
    await act(async () => {
      dom.reactProps(named(dom, "Refresh status")).onClick();
      await turn();
    });
    assert.match(
      dom.container.textContent,
      /No runtimes were reported in the last scan/,
    );
    assert.match(
      dom.container.textContent,
      /Report received · No runtimes/,
      "empty report footer must not contradict the empty runtime list",
    );
    assert.doesNotMatch(dom.container.textContent, /Runtime reported/);
    assert.match(dom.container.textContent, /owlspace integrate discover/);
    assert.match(dom.container.textContent, /owlspace daemon status/);
    assert.ok(named(dom, "Add Agent"), "manual Add Agent path stays available");

    // Part 2: Expired Agent connect code scrubs secret and regenerates via /agents/{agent}/connect-code.
    await act(() =>
      root.render(
        h(
          QueryClientProvider,
          { client: queryClient },
          h(RegisterAgent, {
            path: { org: orgId, workspace: wsId, machine: machId },
            machine: "Bare Linux Box",
            workspaceName: "Studio",
            observed: { reported_at: "2026-12-27T00:00:00Z", harnesses: [] },
            close: () => {},
            refresh: () => {},
          }),
        ),
      ),
    );
    const nameInput = dom.findAll(
      dom.container,
      (el) =>
        el.tagName === "INPUT" &&
        (el.name === "name" || el.getAttribute("name") === "name"),
    )[0];
    nameInput.value = "Recovery Agent";
    const form = dom.findAll(dom.container, (el) => el.tagName === "FORM")[0];
    await act(async () => {
      dom.reactProps(form).onSubmit({
        preventDefault() {},
        currentTarget: form,
      });
      await delay(20);
    });
    assert.equal(registerCalls, 1);
    assert.doesNotMatch(dom.container.textContent, /owls_aconn_expired_soon/);
    assert.match(
      dom.container.textContent,
      /This one-time connection command has expired/,
    );

    await act(async () => {
      dom.reactProps(named(dom, "Generate new command")).onClick();
      await turn();
    });
    assert.equal(
      registerCalls,
      1,
      "recovery must not duplicate-register the Agent",
    );
    assert.equal(regenerateCalls, 1);
    assert.match(dom.container.textContent, /owls_aconn_fresh_recovery/);
  } finally {
    await act(() => root.unmount());
    queryClient.clear();
  }
});

test("AgentsPage AgentNextSteps prefers the freshly confirmed live binding over a stale roster entry", async (t) => {
  const dom = createTestDom();
  const orgId = "10000000-0000-4000-8000-000000000011";
  const wsId = "10000000-0000-4000-8000-000000000021";
  const machId = "10000000-0000-4000-8000-000000000031";
  const agentId = "10000000-0000-4000-8000-000000000055";
  const workspace = {
    workspace_id: wsId,
    name: "Studio",
    lifecycle: "active",
    effective_role: "admin",
    default_access: "all_members",
  };
  const org = {
    organization_id: orgId,
    name: "OwlFoundry",
    role: "owner",
    suspended: false,
    workspaces: [workspace],
  };
  const machine = {
    machine_id: machId,
    organization_id: orgId,
    name: "Studio MacBook",
    kind: "local_daemon",
    owned_by_me: true,
    credential_active: true,
    workspace_ids: [wsId],
    observed_runtime_capabilities: {
      reported_at: "2026-12-27T00:00:00Z",
      harnesses: [
        {
          harness: "claude",
          version: "1.0.2",
          available_channels: ["headless-stream"],
        },
      ],
    },
  };
  const staleRosterAgent = {
    agent_id: agentId,
    machine_id: machId,
    machine_name: "Studio MacBook",
    name: "Fresh Agent",
    credential_active: false,
    presence: "offline",
    response_eligible: false,
    dispatch_eligible: false,
    owner_can_write: true,
    delivery_purposes: ["attention"],
    desired_runtime_config: null,
    observed_runtime_state: null,
  };
  const liveBindingAgent = {
    agent_id: agentId,
    name: "Fresh Agent",
    credential_active: true,
    presence: "online",
    dm_eligible: true,
    response_eligible: true,
    dispatch_eligible: true,
    owner_can_write: true,
    delivery_purposes: ["work", "attention", "automation"],
    desired_runtime_config: null,
    observed_runtime_state: {
      config_source: "local_override",
      effective: { harness: "claude", channel: "headless-stream" },
      reported_at: "2026-12-27T00:01:00Z",
    },
  };

  class TestFormData extends globalThis.FormData {
    constructor(form) {
      super();
      if (form) {
        for (const el of dom.findAll(
          form,
          (node) => node.tagName === "INPUT" || node.tagName === "SELECT",
        )) {
          const fieldName = el.name || el.getAttribute("name");
          if (!fieldName) continue;
          const type = el.type || el.getAttribute("type");
          const props = dom.reactProps(el);
          if (type === "checkbox") {
            const checked =
              el.checked !== undefined
                ? el.checked
                : Boolean(props?.checked ?? props?.defaultChecked);
            if (checked) this.append(fieldName, el.value ?? props?.value ?? "");
          } else {
            this.append(fieldName, String(el.value ?? ""));
          }
        }
      }
    }
  }

  const { vite, root } = await lifecycleHarness(
    t,
    {
      FormData: TestFormData,
      HTMLElement: dom.HTMLElement,
      navigator: { platform: "Linux" },
      fetch: async (request) => {
        const path = new URL(request.url).pathname;
        if (path.endsWith("/auth/session"))
          return Response.json({
            account_id: "operator",
            csrf_token: "fixture",
            organizations: [org],
          });
        if (path.endsWith("/cloud/connections")) return Response.json([]);
        if (path.endsWith("/agents/connect-code")) {
          return Response.json({
            agent_id: agentId,
            code: "owls_aconn_live_pref",
            expires_at: new Date(Date.now() + 60_000).toISOString(),
          });
        }
        if (path.endsWith(`/machines/${machId}`)) {
          return Response.json({
            machine,
            agents: [liveBindingAgent],
          });
        }
        return Response.json([]);
      },
    },
    { dom },
  );

  const { queryClient } = await vite.ssrLoadModule("/src/api/session.ts");
  const { AgentsPage } = await vite.ssrLoadModule("/src/pages/Fleet.tsx");
  const { WorkspaceProjection } = await vite.ssrLoadModule(
    "/src/shell/WorkspaceProjection.ts",
  );

  queryClient.setQueryData(["cloud-connections", orgId], []);
  const router = createMemoryRouter(
    [
      {
        path: `/${wsId}/agents`,
        element: h(
          WorkspaceProjection.Provider,
          {
            value: {
              interruptedAt: 0,
              channels: {
                data: [],
                isSuccess: true,
                error: null,
                refetch: async () => {},
              },
              people: {
                roster: [],
                agents: [staleRosterAgent],
                fleet: [
                  { machine, agents: [staleRosterAgent], pending: false },
                ],
                fleetPending: false,
                fleetError: null,
              },
            },
          },
          h(AgentsPage, {
            org,
            workspace,
            tenancy: "single_organization",
            account: "operator",
          }),
        ),
      },
    ],
    { initialEntries: [`/${wsId}/agents?machine=${machId}&add=1`] },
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
    const nameInput = dom.findAll(
      dom.container,
      (el) =>
        el.tagName === "INPUT" &&
        (el.name === "name" || el.getAttribute("name") === "name"),
    )[0];
    nameInput.value = "Fresh Agent";
    for (const val of ["read", "write"]) {
      const box = dom.findAll(
        dom.container,
        (el) =>
          el.tagName === "INPUT" &&
          (el.value === val || el.getAttribute("value") === val),
      )[0];
      box.checked = true;
    }
    const form = dom.findAll(dom.container, (el) => el.tagName === "FORM")[0];
    await act(async () => {
      dom.reactProps(form).onSubmit({
        preventDefault() {},
        currentTarget: form,
      });
      await turn();
    });
    await act(async () => {
      await delay(30);
    });
    // Live binding reports credential_active=true + online + response_eligible=true,
    // so AgentNextSteps MUST show "Message agent" despite staleRosterAgent having credential_active=false.
    const dialog = dom.findAll(
      dom.container,
      (el) => el.tagName === "DIALOG",
    )[0];
    assert.ok(dialog, "Add Agent dialog should remain open");
    assert.ok(
      dom.findAll(
        dialog,
        (el) => el.tagName === "BUTTON" && el.textContent === "Message agent",
      )[0],
      "live binding must not be overwritten by stale roster entry",
    );
    assert.doesNotMatch(dialog.textContent, /Message · Queues until online/);
  } finally {
    await act(() => root.unmount());
    router.dispose();
    queryClient.clear();
  }
});

test("RegisterAgent carries unique non-default verified --channel across connect, prompt, regenerate, and qualify without inventing defaults when multiple exist", async (t) => {
  const dom = createTestDom();
  const orgId = "10000000-0000-4000-8000-000000000011";
  const wsId = "10000000-0000-4000-8000-000000000021";
  const machId = "10000000-0000-4000-8000-000000000031";
  const agentId = "10000000-0000-4000-8000-000000000077";

  let bindingAgent = {
    agent_id: agentId,
    name: "Claude PTY Agent",
    credential_active: false,
    presence: "offline",
    response_eligible: false,
    dispatch_eligible: false,
    owner_can_write: true,
    delivery_purposes: ["work", "attention", "automation"],
    desired_runtime_config: null,
    observed_runtime_state: null,
  };
  let issueStep = 0;

  class TestFormData extends globalThis.FormData {
    constructor(form) {
      super();
      if (form) {
        for (const el of dom.findAll(
          form,
          (node) => node.tagName === "INPUT" || node.tagName === "SELECT",
        )) {
          const fieldName = el.name || el.getAttribute("name");
          if (!fieldName) continue;
          const type = el.type || el.getAttribute("type");
          const props = dom.reactProps(el);
          if (type === "checkbox") {
            const checked =
              el.checked !== undefined
                ? el.checked
                : Boolean(props?.checked ?? props?.defaultChecked);
            if (checked) this.append(fieldName, el.value ?? props?.value ?? "");
          } else {
            this.append(fieldName, String(el.value ?? props?.value ?? ""));
          }
        }
      }
    }
  }

  const { vite, root } = await lifecycleHarness(
    t,
    {
      FormData: TestFormData,
      HTMLElement: dom.HTMLElement,
      navigator: { platform: "Linux" },
      fetch: async (request) => {
        const path = new URL(request.url).pathname;
        if (path.endsWith("/auth/session"))
          return Response.json({
            account_id: "operator",
            csrf_token: "fixture",
            organizations: [],
          });
        if (path.endsWith("/agents/connect-code")) {
          issueStep += 1;
          return Response.json({
            agent_id: agentId,
            code: `owls_aconn_pty_${issueStep}`,
            expires_at: new Date(Date.now() + 60_000).toISOString(),
          });
        }
        if (path.endsWith(`/agents/${agentId}/connect-code`)) {
          issueStep += 1;
          return Response.json({
            agent_id: agentId,
            code: `owls_aconn_pty_regen_${issueStep}`,
            expires_at: new Date(Date.now() + 60_000).toISOString(),
          });
        }
        if (path.endsWith(`/machines/${machId}`)) {
          return Response.json({
            machine: {
              machine_id: machId,
              organization_id: orgId,
              name: "PTY Laptop",
              kind: "local_daemon",
              owned_by_me: true,
              credential_active: true,
              workspace_ids: [wsId],
            },
            agents: [bindingAgent],
          });
        }
        return Response.json([]);
      },
    },
    { dom },
  );

  const { queryClient } = await vite.ssrLoadModule("/src/api/session.ts");
  const { RegisterAgent } = await vite.ssrLoadModule(
    "/src/pages/fleet/Agents.tsx",
  );

  try {
    // 1. Single harness (claude) with only non-default verified channel (interactive-pty).
    await act(() =>
      root.render(
        h(
          QueryClientProvider,
          { client: queryClient },
          h(RegisterAgent, {
            key: "single-pty",
            path: { org: orgId, workspace: wsId, machine: machId },
            machine: "PTY Laptop",
            workspaceName: "Studio",
            observed: {
              reported_at: "2026-12-27T00:00:00Z",
              harnesses: [
                {
                  harness: "claude",
                  version: "1.0.2",
                  available_channels: ["interactive-pty"],
                },
              ],
            },
            close: () => {},
            refresh: () => {},
          }),
        ),
      ),
    );
    const nameInput = dom.findAll(
      dom.container,
      (el) =>
        el.tagName === "INPUT" &&
        (el.name === "name" || el.getAttribute("name") === "name"),
    )[0];
    nameInput.value = "Claude PTY Agent";
    const form = dom.findAll(dom.container, (el) => el.tagName === "FORM")[0];
    await act(async () => {
      dom.reactProps(form).onSubmit({
        preventDefault() {},
        currentTarget: form,
      });
      await turn();
    });
    assert.match(
      dom.container.textContent,
      /--harness claude --channel interactive-pty --token owls_aconn_pty_1/,
      "unique non-default verified channel must be passed in connect command",
    );
    const promptTextarea = dom.findAll(
      dom.container,
      (el) => el.tagName === "TEXTAREA",
    )[0];
    const promptValue =
      promptTextarea.value ||
      dom.reactProps(promptTextarea)?.value ||
      promptTextarea.textContent;
    assert.match(
      promptValue,
      /--harness claude --channel interactive-pty --token owls_aconn_pty_1 --non-interactive --json/,
      "agent prompt must carry the same non-default channel",
    );

    // Activate then revoke -> regenerate must preserve --harness claude --channel interactive-pty!
    bindingAgent = {
      ...bindingAgent,
      credential_active: true,
      presence: "online",
      response_eligible: true,
      observed_runtime_state: null,
    };
    await act(async () => {
      dom.reactProps(named(dom, "Refresh status")).onClick();
      await turn();
    });
    assert.match(
      dom.container.textContent,
      /owlspace integrate qualify --harness claude --channel interactive-pty/,
      "online unreported qualify guidance must pass the same non-default channel",
    );

    bindingAgent = {
      ...bindingAgent,
      credential_active: false,
      presence: "offline",
    };
    await act(async () => {
      dom.reactProps(named(dom, "Refresh status")).onClick();
      await turn();
    });
    await act(async () => {
      dom.reactProps(named(dom, "Generate new command")).onClick();
      await turn();
    });
    assert.match(
      dom.container.textContent,
      /--harness claude --channel interactive-pty --token owls_aconn_pty_regen_2/,
      "regenerated command must keep the verified non-default channel",
    );

    // 2. Multiple verified channels -> never picks a default automatically; renders channel selector.
    await act(() =>
      root.render(
        h(
          QueryClientProvider,
          { client: queryClient },
          h(RegisterAgent, {
            key: "multi-channel",
            path: { org: orgId, workspace: wsId, machine: machId },
            machine: "PTY Laptop",
            workspaceName: "Studio",
            observed: {
              reported_at: "2026-12-27T00:00:00Z",
              harnesses: [
                {
                  harness: "claude",
                  version: "1.0.2",
                  available_channels: ["headless-stream", "interactive-pty"],
                },
              ],
            },
            close: () => {},
            refresh: () => {},
          }),
        ),
      ),
    );
    const channelInput = dom.findAll(
      dom.container,
      (el) =>
        el.tagName === "INPUT" &&
        (el.name === "channel" || el.getAttribute("name") === "channel"),
    )[0];
    assert.ok(
      channelInput,
      "multiple verified channels must expose a channel picker",
    );
    assert.match(dom.container.textContent, /Connection method/);
    const name2 = dom.findAll(
      dom.container,
      (el) =>
        el.tagName === "INPUT" &&
        (el.name === "name" || el.getAttribute("name") === "name"),
    )[0];
    name2.value = "Multi Channel Agent";
    const form2 = dom.findAll(dom.container, (el) => el.tagName === "FORM")[0];
    await act(async () => {
      dom.reactProps(form2).onSubmit({
        preventDefault() {},
        currentTarget: form2,
      });
      await turn();
    });
    assert.match(
      dom.container.textContent,
      /--harness claude --token owls_aconn_pty_3/,
      "omitting channel selection must not fabricate a channel",
    );
    assert.doesNotMatch(dom.container.textContent, /--channel headless-stream/);
  } finally {
    await act(() => root.unmount());
    queryClient.clear();
  }
});

test("prewarmed shared ['machine-binding', path] credential_active:true cache never scrubs freshly issued codes on reissue or registration", async (t) => {
  const dom = createTestDom();
  const orgId = "10000000-0000-4000-8000-000000000011";
  const wsId = "10000000-0000-4000-8000-000000000021";
  const machId = "10000000-0000-4000-8000-000000000031";
  const agentId = "10000000-0000-4000-8000-000000000088";
  const bindingPath = { org: orgId, workspace: wsId, machine: machId };
  const machineRow = {
    machine_id: machId,
    organization_id: orgId,
    name: "Studio MacBook",
    kind: "local_daemon",
    owned_by_me: true,
    credential_active: true,
    workspace_ids: [wsId],
  };
  const makeAgent = (active) => ({
    agent_id: agentId,
    name: "Reconnect Agent",
    credential_active: active,
    presence: active ? "online" : "offline",
    dm_eligible: active,
    response_eligible: active,
    dispatch_eligible: active,
    owner_can_write: true,
    delivery_purposes: ["work", "attention", "automation"],
    desired_runtime_config: null,
    observed_runtime_state: active
      ? {
          config_source: "local_override",
          effective: { harness: "claude", channel: "headless-stream" },
          reported_at: "2026-12-27T00:05:00Z",
        }
      : null,
  });

  const bindingRequests = [];
  class TestFormData extends globalThis.FormData {
    constructor(form) {
      super();
      if (form) {
        for (const el of dom.findAll(
          form,
          (node) => node.tagName === "INPUT" || node.tagName === "SELECT",
        )) {
          const fieldName = el.name || el.getAttribute("name");
          if (!fieldName) continue;
          const type = el.type || el.getAttribute("type");
          const props = dom.reactProps(el);
          if (type === "checkbox") {
            if (el.checked ?? props?.defaultChecked)
              this.append(fieldName, el.value ?? props?.value ?? "");
          } else {
            this.append(fieldName, String(el.value ?? props?.value ?? ""));
          }
        }
      }
    }
  }

  const { vite, root } = await lifecycleHarness(
    t,
    {
      FormData: TestFormData,
      HTMLElement: dom.HTMLElement,
      navigator: { platform: "Linux" },
      fetch: async (request) => {
        const path = new URL(request.url).pathname;
        if (path.endsWith("/auth/session"))
          return Response.json({
            account_id: "operator",
            csrf_token: "fixture",
            organizations: [],
          });
        if (path.endsWith(`/agents/${agentId}/connect-code`)) {
          return Response.json({
            agent_id: agentId,
            code: "owls_aconn_reissued_secret_no_scrub",
            expires_at: new Date(Date.now() + 60_000).toISOString(),
          });
        }
        if (path.endsWith("/agents/connect-code")) {
          return Response.json({
            agent_id: agentId,
            code: "owls_aconn_registered_secret_no_scrub",
            expires_at: new Date(Date.now() + 60_000).toISOString(),
          });
        }
        if (path.endsWith(`/machines/${machId}`)) {
          const deferred = Promise.withResolvers();
          bindingRequests.push({ ...deferred, signal: request.signal });
          return deferred.promise;
        }
        return Response.json([]);
      },
    },
    { dom },
  );

  const { queryClient } = await vite.ssrLoadModule("/src/api/session.ts");
  const { queryAuthorityScope } = await vite.ssrLoadModule(
    "/src/api/runtime-authority.ts",
  );
  const { LocalAgentDetails, RegisterAgent, machineBindingOptions } =
    await vite.ssrLoadModule("/src/pages/fleet/Agents.tsx");

  try {
    // Prewarm shared ["machine-binding", bindingPath] cache with stale credential_active:true (NO invalidateQueries).
    queryClient.setQueryData(machineBindingOptions(bindingPath).queryKey, {
      machine: machineRow,
      agents: [makeAgent(true)],
    });

    // Path 1: Reissue via LocalAgentDetails -> ConnectCodeDialog after revocation.
    await act(() =>
      root.render(
        h(
          QueryClientProvider,
          { client: queryClient },
          h(LocalAgentDetails, {
            path: { ...bindingPath, agent: agentId },
            agent: makeAgent(false),
            observedMachine: {
              reported_at: "2026-12-27T00:00:00Z",
              harnesses: [],
            },
            edit: true,
            cleanup: true,
            reconnect: true,
            includeInstructions: false,
            refresh: async () => {},
          }),
        ),
      ),
    );
    await act(async () => {
      dom.reactProps(named(dom, "Connect Agent")).onClick();
      await turn();
    });
    const connectDialog = dom.findAll(
      dom.container,
      (el) => el.tagName === "DIALOG",
    )[0];
    const form1 = dom.findAll(connectDialog, (el) => el.tagName === "FORM")[0];
    await act(async () => {
      dom.reactProps(form1).onSubmit({
        preventDefault() {},
        currentTarget: form1,
      });
      await turn();
    });
    assert.match(
      dom.container.textContent,
      /owls_aconn_reissued_secret_no_scrub/,
      "stale active cache must NOT scrub freshly reissued code before new GET resolves",
    );
    assert.equal(bindingRequests.length, 1);

    // Ensure no queryKey in QueryClient contains the secret and scope matching is preserved.
    for (const q of queryClient.getQueryCache().getAll()) {
      const serialized = JSON.stringify(q.queryKey);
      assert.ok(
        !serialized.includes("owls_aconn_"),
        `queryKey must never contain a secret: ${serialized}`,
      );
      if (q.queryKey[0] === "machine-binding") {
        assert.deepEqual(queryAuthorityScope(q.queryKey), {
          org: orgId,
          workspace: wsId,
        });
      }
    }

    // Delayed first GET returns inactive -> must remain waiting with code intact!
    await act(async () => {
      bindingRequests[0].resolve(
        Response.json({ machine: machineRow, agents: [makeAgent(false)] }),
      );
      await delay(10);
    });
    assert.match(
      dom.container.textContent,
      /owls_aconn_reissued_secret_no_scrub/,
    );
    assert.match(dom.container.textContent, /Waiting for runtime to connect/);

    // Subsequent real activation GET returns active -> now scrubs code and activates!
    await act(async () => {
      dom.reactProps(named(dom, "Refresh status")).onClick();
      await turn();
    });
    assert.equal(bindingRequests.length, 2);
    await act(async () => {
      bindingRequests[1].resolve(
        Response.json({ machine: machineRow, agents: [makeAgent(true)] }),
      );
      await delay(10);
    });
    assert.doesNotMatch(
      dom.container.textContent,
      /owls_aconn_reissued_secret_no_scrub/,
    );
    assert.match(dom.container.textContent, /Connected and eligible to reply/);

    // Path 2: Fresh registration via RegisterAgent with prewarmed active shared cache.
    bindingRequests.length = 0;
    queryClient.setQueryData(machineBindingOptions(bindingPath).queryKey, {
      machine: machineRow,
      agents: [makeAgent(true)],
    });
    await act(() =>
      root.render(
        h(
          QueryClientProvider,
          { client: queryClient },
          h(RegisterAgent, {
            key: "fresh-with-stale-cache",
            path: bindingPath,
            machine: "Studio MacBook",
            workspaceName: "Studio",
            observed: { reported_at: "2026-12-27T00:00:00Z", harnesses: [] },
            close: () => {},
            refresh: () => {},
          }),
        ),
      ),
    );
    const nameInput = dom.findAll(
      dom.container,
      (el) =>
        el.tagName === "INPUT" &&
        (el.name === "name" || el.getAttribute("name") === "name"),
    )[0];
    nameInput.value = "Reconnect Agent";
    for (const val of ["read", "write"]) {
      const box = dom.findAll(
        dom.container,
        (el) =>
          el.tagName === "INPUT" &&
          (el.value === val || el.getAttribute("value") === val),
      )[0];
      box.checked = true;
    }
    const form2 = dom.findAll(dom.container, (el) => el.tagName === "FORM")[0];
    await act(async () => {
      dom.reactProps(form2).onSubmit({
        preventDefault() {},
        currentTarget: form2,
      });
      await turn();
    });
    assert.match(
      dom.container.textContent,
      /owls_aconn_registered_secret_no_scrub/,
    );
    assert.equal(bindingRequests.length, 1);
    await act(async () => {
      bindingRequests[0].resolve(
        Response.json({ machine: machineRow, agents: [makeAgent(false)] }),
      );
      await delay(10);
    });
    assert.match(
      dom.container.textContent,
      /owls_aconn_registered_secret_no_scrub/,
    );
    await act(async () => {
      dom.reactProps(named(dom, "Refresh status")).onClick();
      await turn();
    });
    await act(async () => {
      bindingRequests[1].resolve(
        Response.json({ machine: machineRow, agents: [makeAgent(true)] }),
      );
      await delay(10);
    });
    assert.doesNotMatch(
      dom.container.textContent,
      /owls_aconn_registered_secret_no_scrub/,
    );
    assert.match(dom.container.textContent, /Connected and eligible to reply/);
  } finally {
    await act(() => root.unmount());
    queryClient.clear();
  }
});

test("FirstDeviceGuide refreshes workspace fleet on Add Agent and AgentsPage preserves requested machine across delayed projection refresh without bypassing choices or overriding user selection", async (t) => {
  const dom = createTestDom();
  const orgId = "10000000-0000-4000-8000-000000000011";
  const wsId = "10000000-0000-4000-8000-000000000021";
  const newMachId = "10000000-0000-4000-8000-000000000091";
  const otherMachId = "10000000-0000-4000-8000-000000000092";
  const unauthMachId = "10000000-0000-4000-8000-000000000093";
  const setupId = "20000000-0000-4000-8000-000000000091";
  const workspace = {
    workspace_id: wsId,
    name: "Studio",
    lifecycle: "active",
    effective_role: "admin",
    default_access: "all_members",
  };
  const org = {
    organization_id: orgId,
    name: "OwlFoundry",
    role: "owner",
    suspended: false,
    workspaces: [workspace],
  };
  const makeMachine = (machine_id, name, overrides = {}) => ({
    machine_id,
    organization_id: orgId,
    name,
    kind: "local_daemon",
    owned_by_me: true,
    credential_active: true,
    workspace_ids: [wsId],
    observed_runtime_capabilities: {
      reported_at: "2026-12-27T00:00:00Z",
      harnesses: [
        {
          harness: "claude",
          version: "1.0.2",
          available_channels: ["headless-stream"],
        },
      ],
    },
    ...overrides,
  });

  let workspaceFleetFetches = 0;
  let orgMachines = [];
  let redeemed = false;

  const { vite, root } = await lifecycleHarness(
    t,
    {
      HTMLElement: dom.HTMLElement,
      navigator: { platform: "Linux" },
      fetch: async (request) => {
        const path = new URL(request.url).pathname;
        if (path.endsWith("/auth/session"))
          return Response.json({
            account_id: "operator",
            csrf_token: "fixture",
            organizations: [org],
          });
        if (path.endsWith("/capabilities"))
          return Response.json({ auth_owlauth: false });
        if (path.endsWith("/cloud/connections")) return Response.json([]);
        if (path.endsWith(`/workspaces/${wsId}/agents`)) {
          workspaceFleetFetches += 1;
          return Response.json([]);
        }
        if (path.endsWith(`/organizations/${orgId}/machines`)) {
          return Response.json(orgMachines);
        }
        if (
          path.endsWith("/machine-enrollments") &&
          request.method === "POST"
        ) {
          return Response.json({
            setup_id: setupId,
            code: "owls_enr_first_device",
            expires_at: new Date(Date.now() + 60_000).toISOString(),
          });
        }
        if (path.endsWith(`/machine-enrollments/${setupId}`)) {
          return Response.json({
            setup_id: setupId,
            expires_at: new Date(Date.now() + 60_000).toISOString(),
            redeemed_machine_id: redeemed ? newMachId : null,
          });
        }
        return Response.json([]);
      },
    },
    { dom },
  );

  const { queryClient } = await vite.ssrLoadModule("/src/api/session.ts");
  const { workspaceAgentsOptions } =
    await vite.ssrLoadModule("/src/api/boards.ts");
  const { FirstDeviceGuide } = await vite.ssrLoadModule(
    "/src/pages/boards/FirstDeviceGuide.tsx",
  );
  const { AgentsPage } = await vite.ssrLoadModule("/src/pages/Fleet.tsx");
  const { WorkspaceProjection } = await vite.ssrLoadModule(
    "/src/shell/WorkspaceProjection.ts",
  );

  queryClient.setQueryData(["capabilities", 0, true], { auth_owlauth: false });
  queryClient.setQueryData(["cloud-connections", orgId], []);
  // Seed a stale empty workspace fleet query (simulating AppShell holding an empty projection when WS misses).
  const wsFleetOpts = workspaceAgentsOptions({ org: orgId, workspace: wsId });
  queryClient.setQueryData(wsFleetOpts.queryKey, []);
  const invalidateSpy = t.mock.method(queryClient, "invalidateQueries");

  // Part 1: FirstDeviceGuide clicking Add Agent invalidates the target workspace fleet and navigates to ?machine=<id>&add=1.
  const guideRouter = createMemoryRouter(
    [
      {
        path: `/${wsId}/boards`,
        element: h(FirstDeviceGuide, {
          props: { org, workspace, tenancy: "single_organization" },
          account: "operator",
        }),
      },
      { path: `/${wsId}/agents`, element: h("div", null, "Agents Target") },
    ],
    { initialEntries: [`/${wsId}/boards`] },
  );

  try {
    await act(() =>
      root.render(
        h(
          QueryClientProvider,
          { client: queryClient },
          h(RouterProvider, { router: guideRouter }),
        ),
      ),
    );
    await act(async () => {
      await delay(20);
    });
    await act(async () => {
      dom.reactProps(named(dom, "Register device")).onClick();
      await turn();
    });
    orgMachines = [makeMachine(newMachId, "Fresh Studio Mac")];
    redeemed = true;
    await act(async () => {
      dom.reactProps(named(dom, "Refresh status")).onClick();
      await delay(20);
    });
    const beforeCalls = invalidateSpy.mock.callCount();
    await act(async () => {
      dom.reactProps(named(dom, "Add Agent")).onClick();
      await turn();
    });
    assert.ok(
      invalidateSpy.mock.callCount() > beforeCalls,
      "FirstDeviceGuide Add Agent must trigger workspace fleet refresh",
    );
    assert.equal(guideRouter.state.location.pathname, `/${wsId}/agents`);
    assert.deepEqual(
      Object.fromEntries(
        new URLSearchParams(guideRouter.state.location.search),
      ),
      { machine: newMachId, add: "1" },
    );

    // Part 2: AgentsPage opened while AppShell projection is still empty -> preserves requested ID until authorized choice appears.
    let setFleetExternal;
    function DelayedAgentsHost({ initialUrl }) {
      const [fleet, setFleet] = useState([]);
      setFleetExternal = setFleet;
      const [router] = useState(() =>
        createMemoryRouter(
          [
            {
              path: `/${wsId}/agents`,
              element: h(AgentsPage, {
                org,
                workspace,
                tenancy: "single_organization",
                account: "operator",
              }),
            },
          ],
          { initialEntries: [initialUrl] },
        ),
      );
      return h(
        WorkspaceProjection.Provider,
        {
          value: {
            interruptedAt: 0,
            channels: {
              data: [],
              isSuccess: true,
              error: null,
              refetch: async () => {},
            },
            people: {
              roster: [],
              agents: [],
              fleet,
              fleetPending: false,
              fleetError: null,
            },
          },
        },
        h(RouterProvider, { router }),
      );
    }

    await act(() =>
      root.render(
        h(
          QueryClientProvider,
          { client: queryClient },
          h(DelayedAgentsHost, {
            key: "delayed-target",
            initialUrl: `/${wsId}/agents?machine=${newMachId}&add=1`,
          }),
        ),
      ),
    );
    await act(async () => {
      await delay(10);
    });
    // Initially fleet is empty -> chooser is shown (no unauthorized bypass).
    assert.match(dom.container.textContent, /Where will this Agent run\?/);
    // Now delayed projection arrives with authorized newMachId -> AddAgent auto-selects it!
    await act(async () => {
      setFleetExternal([
        {
          machine: makeMachine(newMachId, "Fresh Studio Mac"),
          agents: [],
          pending: false,
        },
      ]);
      await turn();
    });
    assert.match(
      dom.container.textContent,
      /Register an Agent on Fresh Studio Mac in workspace Studio/,
    );

    // Part 3: User manually selects another machine while requested target is delayed -> later refresh MUST NOT override user choice.
    await act(() =>
      root.render(
        h(
          QueryClientProvider,
          { client: queryClient },
          h(DelayedAgentsHost, {
            key: "user-override",
            initialUrl: `/${wsId}/agents?machine=${newMachId}&add=1`,
          }),
        ),
      ),
    );
    await act(async () => {
      setFleetExternal([
        {
          machine: makeMachine(otherMachId, "Existing Box"),
          agents: [],
          pending: false,
        },
      ]);
      await turn();
    });
    const pickOther = button(dom, (el) =>
      el.textContent.includes("Existing Box"),
    );
    await act(async () => {
      dom.reactProps(pickOther).onClick();
      await turn();
    });
    assert.match(
      dom.container.textContent,
      /Register an Agent on Existing Box/,
    );
    // Now requested target arrives late -> must keep Existing Box!
    await act(async () => {
      setFleetExternal([
        {
          machine: makeMachine(otherMachId, "Existing Box"),
          agents: [],
          pending: false,
        },
        {
          machine: makeMachine(newMachId, "Fresh Studio Mac"),
          agents: [],
          pending: false,
        },
      ]);
      await turn();
    });
    assert.match(
      dom.container.textContent,
      /Register an Agent on Existing Box/,
    );

    // Part 4: Unauthorized requested machine (owned_by_me: false) must NEVER bypass choices!
    await act(() =>
      root.render(
        h(
          QueryClientProvider,
          { client: queryClient },
          h(DelayedAgentsHost, {
            key: "unauth-target",
            initialUrl: `/${wsId}/agents?machine=${unauthMachId}&add=1`,
          }),
        ),
      ),
    );
    await act(async () => {
      setFleetExternal([
        {
          machine: makeMachine(unauthMachId, "Foreign Machine", {
            owned_by_me: false,
          }),
          agents: [],
          pending: false,
        },
      ]);
      await turn();
    });
    const unauthDialog = dom.findAll(
      dom.container,
      (el) => el.tagName === "DIALOG",
    )[0];
    assert.match(unauthDialog.textContent, /Where will this Agent run\?/);
    assert.doesNotMatch(unauthDialog.textContent, /Foreign Machine/);
    void workspaceFleetFetches;
  } finally {
    await act(() => root.unmount());
    guideRouter.dispose();
    queryClient.clear();
  }
});

test("organization-only enrollment without workspace write access states the requirement truthfully and hides Attach/Add Agent", async (t) => {
  const dom = createTestDom();
  const orgId = "10000000-0000-4000-8000-000000000011";
  const wsId = "10000000-0000-4000-8000-000000000021";
  const machId = "10000000-0000-4000-8000-000000000099";
  const setupId = "20000000-0000-4000-8000-000000000098";
  const org = {
    organization_id: orgId,
    role: "member",
    suspended: false,
    workspaces: [
      {
        workspace_id: wsId,
        name: "Viewer Space",
        lifecycle: "active",
        effective_role: "viewer",
      },
    ],
  };
  let machines = [];
  let redeemed = false;

  const { vite, root } = await lifecycleHarness(
    t,
    {
      CSS: { supports: () => false },
      HTMLElement: dom.HTMLElement,
      navigator: { platform: "Linux" },
      fetch: async (request) => {
        const path = new URL(request.url).pathname;
        if (path.endsWith("/auth/session"))
          return Response.json({
            account_id: "member-no-ws-write",
            csrf_token: "fixture",
            organizations: [org],
          });
        if (path.endsWith("/capabilities"))
          return Response.json({ auth_owlauth: false });
        if (path.endsWith("/machines"))
          return Response.json(path.includes("/workspaces/") ? [] : machines);
        if (path.endsWith("/machine-enrollments")) {
          return Response.json({
            setup_id: setupId,
            code: "owls_enr_org_only_no_write",
            expires_at: new Date(Date.now() + 60_000).toISOString(),
          });
        }
        if (path.endsWith(`/machine-enrollments/${setupId}`)) {
          return Response.json({
            setup_id: setupId,
            expires_at: new Date(Date.now() + 60_000).toISOString(),
            redeemed_machine_id: redeemed ? machId : null,
          });
        }
        return Response.json([]);
      },
    },
    { dom },
  );

  const { queryClient } = await vite.ssrLoadModule("/src/api/session.ts");
  const { MachinesPage } = await vite.ssrLoadModule("/src/pages/Machines.tsx");
  const router = createMemoryRouter(
    [
      {
        path: "/organization/settings/machines",
        element: h(MachinesPage, {
          org,
          account: "member-no-ws-write",
          tenancy: "single_organization",
        }),
      },
    ],
    { initialEntries: ["/organization/settings/machines?setup=local"] },
  );
  queryClient.setQueryData(
    ["organization-machines", orgId, false, "member-no-ws-write"],
    machines,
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
    await act(async () => {
      dom.reactProps(named(dom, "Register device")).onClick();
      await turn();
    });
    machines = [
      {
        machine_id: machId,
        name: "Org Only Laptop",
        workspace_ids: [],
        kind: "local_daemon",
        owned_by_me: true,
        credential_active: true,
        observed_runtime_capabilities: {
          reported_at: "2026-12-27T00:00:00Z",
          harnesses: [],
        },
      },
    ];
    redeemed = true;
    await act(async () => {
      dom.reactProps(named(dom, "Refresh status")).onClick();
      await delay(10);
    });
    assert.match(dom.container.textContent, /Organization only · Not attached/);
    assert.match(
      dom.container.textContent,
      /Workspace write access is required to attach this device and add an Agent/,
    );
    assert.equal(named(dom, "Attach to Workspace"), undefined);
    assert.equal(named(dom, "Add Agent"), undefined);
    assert.ok(named(dom, "Done"));
  } finally {
    await act(() => root.unmount());
    router.dispose();
    queryClient.clear();
  }
});

test("AgentsPage, inspector, and onboarding wizard enforce server dm_eligible across new DMs, existing DMs, viewers, access loss, and scope switches", async (t) => {
  const dom = createTestDom();
  const orgId = "10000000-0000-4000-8000-000000000011";
  const otherOrgId = "10000000-0000-4000-8000-000000000012";
  const wsId = "10000000-0000-4000-8000-000000000021";
  const otherWsId = "10000000-0000-4000-8000-000000000022";
  const machId = "10000000-0000-4000-8000-000000000031";
  const agentId = "10000000-0000-4000-8000-000000000066";
  const dmId = "10000000-0000-4000-8000-000000000067";
  const workspace = {
    workspace_id: wsId,
    name: "Studio",
    lifecycle: "active",
    effective_role: "admin",
    default_access: "all_members",
  };
  const org = {
    organization_id: orgId,
    name: "OwlFoundry",
    role: "owner",
    suspended: false,
    workspaces: [workspace],
  };
  const machine = {
    machine_id: machId,
    organization_id: orgId,
    name: "Studio MacBook",
    kind: "local_daemon",
    owned_by_me: true,
    credential_active: true,
    workspace_ids: [wsId],
    observed_runtime_capabilities: {
      reported_at: "2026-12-27T00:00:00Z",
      harnesses: [
        {
          harness: "claude",
          version: "1.0.2",
          available_channels: ["headless-stream"],
        },
      ],
    },
  };

  const payloads = [];
  let dmPutCalls = 0;
  let dmPutStatus = 200;
  let liveAgent = {
    agent_id: agentId,
    name: "Scoped Agent",
    credential_active: true,
    presence: "offline",
    dm_eligible: false,
    response_eligible: false,
    dispatch_eligible: false,
    owner_can_write: true,
    delivery_purposes: ["work", "attention", "automation"],
    desired_runtime_config: null,
    observed_runtime_state: null,
  };

  class TestFormData extends globalThis.FormData {
    constructor(form) {
      super();
      if (form) {
        for (const el of dom.findAll(
          form,
          (node) => node.tagName === "INPUT" || node.tagName === "SELECT",
        )) {
          const fieldName = el.name || el.getAttribute("name");
          if (!fieldName) continue;
          const type = el.type || el.getAttribute("type");
          const props = dom.reactProps(el);
          if (type === "checkbox") {
            const checked =
              el.checked !== undefined
                ? el.checked
                : Boolean(props?.checked ?? props?.defaultChecked);
            if (checked) this.append(fieldName, el.value ?? props?.value ?? "");
          } else {
            this.append(fieldName, String(el.value ?? props?.value ?? ""));
          }
        }
      }
    }
  }

  const { vite, root } = await lifecycleHarness(
    t,
    {
      FormData: TestFormData,
      HTMLElement: dom.HTMLElement,
      navigator: { platform: "Linux" },
      fetch: async (request) => {
        const path = new URL(request.url).pathname;
        if (path.endsWith("/auth/session"))
          return Response.json({
            account_id: "operator",
            csrf_token: "fixture",
            organizations: [org],
          });
        if (path.endsWith("/cloud/connections")) return Response.json([]);
        if (path.endsWith("/agents/connect-code")) {
          const body = await request.json();
          payloads.push(body);
          return Response.json({
            agent_id: agentId,
            code: `owls_aconn_grant_${payloads.length}`,
            expires_at: new Date(Date.now() + 60_000).toISOString(),
          });
        }
        if (path.endsWith(`/machines/${machId}`)) {
          return Response.json({
            machine,
            agents: [liveAgent],
          });
        }
        if (
          path.endsWith(`/agent-dms/${agentId}`) &&
          request.method === "PUT"
        ) {
          dmPutCalls += 1;
          if (dmPutStatus !== 200) {
            return new Response(JSON.stringify({ message: "Forbidden" }), {
              status: dmPutStatus,
              headers: { "content-type": "application/json" },
            });
          }
          return Response.json({ id: dmId });
        }
        return Response.json([]);
      },
    },
    { dom },
  );

  const { queryClient } = await vite.ssrLoadModule("/src/api/session.ts");
  const { AgentsPage } = await vite.ssrLoadModule("/src/pages/Fleet.tsx");
  const { AgentMessage } = await vite.ssrLoadModule(
    "/src/pages/fleet/AgentMessage.tsx",
  );
  const { WorkspaceProjection } = await vite.ssrLoadModule(
    "/src/shell/WorkspaceProjection.ts",
  );
  const { NavigationGuard, useShellGuard } = await vite.ssrLoadModule(
    "/src/shell/NavigationGuard.tsx",
  );
  const GuardedAgents = (props) => {
    const guard = useShellGuard(false);
    return h(NavigationGuard, { guard }, h(AgentsPage, props));
  };

  queryClient.setQueryData(["cloud-connections", orgId], []);
  const renderAddWizard = (
    key,
    {
      existingChannels = [],
      route = `/${wsId}/agents?machine=${machId}&add=1`,
      rosterAgents = [],
      role = "admin",
    } = {},
  ) => {
    const router = createMemoryRouter(
      [
        {
          path: `/${wsId}/agents`,
          element: h(
            WorkspaceProjection.Provider,
            {
              value: {
                interruptedAt: 0,
                channels: {
                  data: existingChannels,
                  isSuccess: true,
                  error: null,
                  refetch: async () => {},
                },
                people: {
                  roster: [],
                  agents: rosterAgents,
                  fleet: [{ machine, agents: rosterAgents, pending: false }],
                  fleetPending: false,
                  fleetError: null,
                },
              },
            },
            h(GuardedAgents, {
              org,
              workspace: { ...workspace, effective_role: role },
              tenancy: "single_organization",
              account: "operator",
            }),
          ),
        },
        { path: `/${wsId}/dms/:id`, element: h("div", null, "Opened DM") },
      ],
      { initialEntries: [route] },
    );
    return {
      router,
      mount: () =>
        act(() =>
          root.render(
            h(
              QueryClientProvider,
              { client: queryClient },
              h(RouterProvider, { key, router }),
            ),
          ),
        ),
    };
  };

  try {
    // 1. Server dm_eligible=false AND omitted dm_eligible (fail-closed) MUST suppress Message agent /
    //    queue CTA across offline, unknown, and online — even when form checkboxes included Read+Write!
    for (const [label, checks, dmEligible] of [
      ["empty-false", [], false],
      ["read-write-but-server-false", ["read", "write"], false],
      ["missing-field", ["read"], undefined],
    ]) {
      liveAgent = {
        ...liveAgent,
        credential_active: true,
        presence: "offline",
        dm_eligible: dmEligible,
        response_eligible: false,
        observed_runtime_state: null,
      };
      const session = renderAddWizard(label);
      await session.mount();
      const dialog = () =>
        dom.findAll(dom.container, (el) => el.tagName === "DIALOG")[0];
      const nameInput = dom.findAll(
        dialog(),
        (el) =>
          el.tagName === "INPUT" &&
          (el.name === "name" || el.getAttribute("name") === "name"),
      )[0];
      nameInput.value = `Agent ${label}`;
      for (const val of checks) {
        const box = dom.findAll(
          dialog(),
          (el) =>
            el.tagName === "INPUT" &&
            (el.value === val || el.getAttribute("value") === val),
        )[0];
        box.checked = true;
      }
      const form = dom.findAll(dialog(), (el) => el.tagName === "FORM")[0];
      await act(async () => {
        dom.reactProps(form).onSubmit({
          preventDefault() {},
          currentTarget: form,
        });
        await turn();
      });
      await act(async () => {
        await delay(30);
      });
      assert.deepEqual(payloads.at(-1).permissions, checks);
      for (const presence of ["offline", "unknown", "online"]) {
        liveAgent = {
          ...liveAgent,
          presence,
          dm_eligible: dmEligible,
          response_eligible: false,
          observed_runtime_state:
            presence === "online"
              ? {
                  config_source: "local_override",
                  effective: { harness: "claude", channel: "headless-stream" },
                  reported_at: "2026-12-27T00:05:00Z",
                }
              : null,
        };
        await act(async () => {
          const refreshBtn = dom.findAll(
            dialog(),
            (el) =>
              el.tagName === "BUTTON" && el.textContent === "Refresh status",
          )[0];
          if (refreshBtn) dom.reactProps(refreshBtn).onClick();
          await delay(20);
        });
        if (checks.includes("read")) {
          // User checked Read, yet server says dm_eligible=false/undefined -> stay neutral (never blame missing Read).
          assert.match(dialog().textContent, /Direct messages unavailable/);
          assert.doesNotMatch(
            dialog().textContent,
            /No Read permission · Cannot DM|without Read permission/i,
          );
        } else {
          // User submitted [] without Read AND server agrees dm_eligible=false -> explain missing Read specifically.
          assert.match(dialog().textContent, /No Read permission · Cannot DM/);
          assert.match(
            dialog().textContent,
            /without Read permission.*register an Agent with Read and Write permissions/i,
          );
        }
        assert.doesNotMatch(
          dialog().textContent,
          /Message agent|Message · Queues until online|messages will queue|Can reply|Read-only · Cannot reply/,
        );
      }
      session.router.dispose();
    }

    // 2. Server dm_eligible=true + response_eligible=false (e.g., read-only OR missing attention):
    //    allows opening DM across offline/unknown/online, NEVER promises offline queue or replies,
    //    and does NOT blanket-label response_eligible=false as "Read-only".
    liveAgent = {
      ...liveAgent,
      credential_active: true,
      presence: "offline",
      dm_eligible: true,
      response_eligible: false,
      owner_can_write: true,
      delivery_purposes: ["attention"],
      observed_runtime_state: null,
    };
    const readOnlySession = renderAddWizard("read-only");
    await readOnlySession.mount();
    const roDialog = () =>
      dom.findAll(dom.container, (el) => el.tagName === "DIALOG")[0];
    const roName = dom.findAll(
      roDialog(),
      (el) =>
        el.tagName === "INPUT" &&
        (el.name === "name" || el.getAttribute("name") === "name"),
    )[0];
    roName.value = "Observer";
    const roBox = dom.findAll(
      roDialog(),
      (el) =>
        el.tagName === "INPUT" &&
        (el.value === "read" || el.getAttribute("value") === "read"),
    )[0];
    roBox.checked = true;
    const roForm = dom.findAll(roDialog(), (el) => el.tagName === "FORM")[0];
    await act(async () => {
      dom.reactProps(roForm).onSubmit({
        preventDefault() {},
        currentTarget: roForm,
      });
      await turn();
    });
    await act(async () => {
      await delay(30);
    });
    assert.deepEqual(payloads.at(-1).permissions, ["read"]);
    assert.doesNotMatch(
      roDialog().textContent,
      /Message · Queues until online|messages will queue/,
    );
    assert.ok(
      dom.findAll(
        roDialog(),
        (el) => el.tagName === "BUTTON" && el.textContent === "Message agent",
      )[0],
    );

    // unknown presence must NOT say offline queue
    liveAgent = {
      ...liveAgent,
      presence: "unknown",
      dm_eligible: true,
      response_eligible: false,
    };
    await act(async () => {
      dom
        .reactProps(
          dom.findAll(
            roDialog(),
            (el) =>
              el.tagName === "BUTTON" && el.textContent === "Refresh status",
          )[0],
        )
        .onClick();
      await delay(20);
    });
    assert.doesNotMatch(
      roDialog().textContent,
      /Message · Queues until online|messages will queue/,
    );

    // online with dm_eligible=true, response_eligible=false after submitting ["read"] explains missing Write specifically
    // while keeping Message agent openable (and never promising Can reply or offline queue).
    liveAgent = {
      ...liveAgent,
      presence: "online",
      dm_eligible: true,
      response_eligible: false,
      observed_runtime_state: {
        config_source: "local_override",
        effective: { harness: "claude", channel: "headless-stream" },
        reported_at: "2026-12-27T00:05:00Z",
      },
    };
    await act(async () => {
      dom
        .reactProps(
          dom.findAll(
            roDialog(),
            (el) =>
              el.tagName === "BUTTON" && el.textContent === "Refresh status",
          )[0],
        )
        .onClick();
      await delay(20);
    });
    assert.match(roDialog().textContent, /Read-only · Cannot reply/);
    assert.match(
      roDialog().textContent,
      /without Write permission.*Register an Agent with Read and Write permissions/i,
    );
    assert.doesNotMatch(
      roDialog().textContent,
      /Can reply|messages will queue/,
    );
    await act(async () => {
      dom
        .reactProps(
          dom.findAll(
            roDialog(),
            (el) =>
              el.tagName === "BUTTON" && el.textContent === "Message agent",
          )[0],
        )
        .onClick();
      await turn();
    });
    assert.equal(dmPutCalls, 1);
    assert.equal(
      readOnlySession.router.state.location.pathname,
      `/${wsId}/dms/${dmId}`,
    );
    readOnlySession.router.dispose();

    // 2b. When user submitted ["read", "write"] yet server still reports dm_eligible=true & response_eligible=false,
    //     guidance stays neutral ("Not eligible to reply") instead of blaming missing Write.
    liveAgent = {
      ...liveAgent,
      presence: "online",
      dm_eligible: true,
      response_eligible: false,
      owner_can_write: true,
      delivery_purposes: ["attention"],
      observed_runtime_state: {
        config_source: "local_override",
        effective: { harness: "claude", channel: "headless-stream" },
        reported_at: "2026-12-27T00:05:00Z",
      },
    };
    const rwIneligibleSession = renderAddWizard("rw-ineligible");
    await rwIneligibleSession.mount();
    const rwDialog = () =>
      dom.findAll(dom.container, (el) => el.tagName === "DIALOG")[0];
    const rwName = dom.findAll(
      rwDialog(),
      (el) =>
        el.tagName === "INPUT" &&
        (el.name === "name" || el.getAttribute("name") === "name"),
    )[0];
    rwName.value = "Neutral Blocked";
    for (const val of ["read", "write"]) {
      const box = dom.findAll(
        rwDialog(),
        (el) =>
          el.tagName === "INPUT" &&
          (el.value === val || el.getAttribute("value") === val),
      )[0];
      box.checked = true;
    }
    const rwForm = dom.findAll(rwDialog(), (el) => el.tagName === "FORM")[0];
    await act(async () => {
      dom.reactProps(rwForm).onSubmit({
        preventDefault() {},
        currentTarget: rwForm,
      });
      await turn();
    });
    await act(async () => {
      await delay(30);
    });
    assert.match(rwDialog().textContent, /Not eligible to reply/);
    assert.doesNotMatch(
      rwDialog().textContent,
      /Read-only|without Write permission/i,
    );
    rwIneligibleSession.router.dispose();

    // 3. AgentsPage roster & AgentInspectorDrawer suppress Message CTA when dm_eligible=false (0 PUTs),
    //    and preserve existing DM links governed by channel can_send (never shadowed by dm_eligible=false).
    const noReadRosterAgent = {
      ...liveAgent,
      name: "No Read Roster Agent",
      presence: "online",
      credential_active: true,
      dm_eligible: false,
      response_eligible: false,
    };
    const rosterSession = renderAddWizard("roster-ineligible", {
      route: `/${wsId}/agents`,
      rosterAgents: [noReadRosterAgent],
    });
    await rosterSession.mount();
    assert.match(dom.container.textContent, /Direct messages unavailable/);
    assert.equal(
      dom.findAll(
        dom.container,
        (el) =>
          el.tagName === "BUTTON" &&
          /^(Message|Message agent)/.test(el.textContent ?? ""),
      ).length,
      0,
      "roster must not render a Message CTA button when dm_eligible=false",
    );
    // Open AgentInspectorDrawer and confirm no Message agent CTA there either.
    const detailsBtn = dom.findAll(
      dom.container,
      (el) => el.tagName === "BUTTON" && el.textContent === "Details",
    )[0];
    await act(async () => {
      dom.reactProps(detailsBtn).onClick();
      await turn();
    });
    const drawer = dom.findAll(
      dom.container,
      (el) => el.tagName === "DIALOG",
    )[0];
    assert.ok(drawer);
    assert.match(drawer.textContent, /Direct messages unavailable/);
    assert.equal(
      dom.findAll(
        drawer,
        (el) =>
          el.tagName === "BUTTON" &&
          /^(Message|Message agent)/.test(el.textContent ?? ""),
      ).length,
      0,
      "inspector drawer must not render a Message CTA button when dm_eligible=false",
    );
    assert.equal(dmPutCalls, 1);
    rosterSession.router.dispose();

    // 4. Existing DM with dm_eligible=false stays governed by channel can_send (true => Message, false => View conversation),
    //    while Viewers never see any Agent DM link even if a stale channels cache holds one.
    for (const [canSend, expectedLabel, isViewer] of [
      [true, "Message", false],
      [false, "View conversation", false],
      [true, null, true],
    ]) {
      const existingRouter = createMemoryRouter(
        [
          {
            path: "/agents",
            element: h(
              WorkspaceProjection.Provider,
              {
                value: {
                  interruptedAt: 0,
                  channels: {
                    data: [
                      {
                        id: dmId,
                        kind: "dm",
                        dm_user_account_id: "operator",
                        dm_agent_id: agentId,
                        can_send: canSend,
                        archived_at: null,
                        has_unread: false,
                        has_unread_mention: false,
                      },
                    ],
                    isSuccess: true,
                    error: null,
                    refetch: async () => {},
                  },
                  people: {
                    roster: [],
                    agents: [],
                    fleet: [],
                    fleetPending: false,
                    fleetError: null,
                  },
                },
              },
              h(AgentMessage, {
                scope: { org: orgId, workspace: wsId },
                account: "operator",
                agent: {
                  ...liveAgent,
                  dm_eligible: false,
                  response_eligible: false,
                  presence: "offline",
                },
                destination: `/${wsId}/dms`,
                readOnly: isViewer,
                isViewer,
                offlineQueueLabel: true,
                refresh: async () => {},
              }),
            ),
          },
        ],
        { initialEntries: ["/agents"] },
      );
      await act(() =>
        root.render(
          h(
            QueryClientProvider,
            { client: queryClient },
            h(RouterProvider, {
              key: `${canSend}-${isViewer}`,
              router: existingRouter,
            }),
          ),
        ),
      );
      const link = dom.findAll(dom.container, (el) => el.tagName === "A")[0];
      if (expectedLabel === null) {
        assert.equal(link, undefined, "viewer must not see Agent DM links");
        assert.match(
          dom.container.textContent,
          /Viewer role cannot message Agents/,
        );
      } else {
        assert.ok(
          link,
          "existing DM must remain accessible when dm_eligible=false",
        );
        assert.equal(link.textContent, expectedLabel);
      }
      existingRouter.dispose();
    }

    // 5. Access-loss 403 on PUT triggers refresh, shows error, drops CTA once dm_eligible flips false,
    //    and clears stale error across org/workspace switches.
    dmPutStatus = 403;
    let refreshCalls = 0;
    const accessLossProps = (scope, agentPatch = {}) => ({
      scope,
      account: "operator",
      agent: {
        ...liveAgent,
        dm_eligible: true,
        response_eligible: true,
        presence: "online",
        ...agentPatch,
      },
      destination: `/${scope.workspace}/dms`,
      readOnly: false,
      refresh: async () => {
        refreshCalls += 1;
      },
    });
    const mountAgentMessage = async (scope, agentPatch = {}) => {
      const router = createMemoryRouter(
        [
          {
            path: "/agents",
            element: h(
              WorkspaceProjection.Provider,
              {
                value: {
                  interruptedAt: 0,
                  channels: {
                    data: [],
                    isSuccess: true,
                    error: null,
                    refetch: async () => {},
                  },
                  people: {
                    roster: [],
                    agents: [],
                    fleet: [],
                    fleetPending: false,
                    fleetError: null,
                  },
                },
              },
              h(AgentMessage, accessLossProps(scope, agentPatch)),
            ),
          },
        ],
        { initialEntries: ["/agents"] },
      );
      await act(() =>
        root.render(
          h(
            QueryClientProvider,
            { client: queryClient },
            h(RouterProvider, { router }),
          ),
        ),
      );
      return router;
    };
    const r1 = await mountAgentMessage({ org: orgId, workspace: wsId });
    await act(async () => {
      const btn = dom.findAll(
        dom.container,
        (el) => el.tagName === "BUTTON" && el.textContent === "Message",
      )[0];
      dom.reactProps(btn).onClick();
      await turn();
    });
    assert.equal(refreshCalls, 1);
    assert.equal(
      dom.findAll(dom.container, (el) => el.getAttribute("role") === "alert")
        .length,
      1,
    );
    // Switching org/workspace clears the prior scope's error cleanly.
    const r2 = await mountAgentMessage({
      org: otherOrgId,
      workspace: otherWsId,
    });
    assert.equal(
      dom.findAll(dom.container, (el) => el.getAttribute("role") === "alert")
        .length,
      0,
    );
    r1.dispose();
    r2.dispose();
  } finally {
    await act(() => root.unmount());
    queryClient.clear();
  }
});
