import assert from "node:assert/strict";
import { test } from "node:test";
import { setTimeout as delay } from "node:timers/promises";
import { URL } from "node:url";
import { QueryClientProvider } from "@tanstack/react-query";
import { act, createElement as h, useState } from "react";
import { createMemoryRouter, RouterProvider, useLocation } from "react-router";
import { lifecycleHarness } from "./lifecycle-harness.mjs";
import { createTestDom } from "./test-dom.mjs";

const { Response } = globalThis;

const orgAId = "0194f320-1001-7000-8000-000000000000";
const orgBId = "0194f320-1002-7000-8000-000000000000";
const ws1Id = "0194f320-2001-7000-8000-000000000000";
const ws2Id = "0194f320-2002-7000-8000-000000000000";
const ws3Id = "0194f320-2003-7000-8000-000000000000";
const accountId = "0194f320-9001-7000-8000-000000000000";
const setupUuid = "0194f320-8001-7000-8000-000000000000";

const syntheticMcpSecret = "owls_pat_synthetic_mcp_0001";
const syntheticExchangeCode = "owls_code_synthetic_cli_0002";

const turn = () => delay(25);

function makeOrg(id, name, role, workspaces, suspended = false) {
  return {
    organization_id: id,
    name,
    kind: "team",
    role,
    suspended,
    workspaces,
  };
}

function makeWs(id, name, effectiveRole = "admin", lifecycle = "active") {
  return {
    workspace_id: id,
    name,
    is_default: id === ws1Id,
    lifecycle,
    effective_role: effectiveRole,
    default_access: "all_members",
  };
}

class DomFormData extends globalThis.FormData {
  constructor(dom, form) {
    super();
    if (!form) return;
    for (const el of dom.findAll(
      form,
      (node) =>
        node.tagName === "INPUT" ||
        node.tagName === "SELECT" ||
        node.tagName === "TEXTAREA",
    )) {
      const name = el.name || el.getAttribute("name");
      if (!name) continue;
      const type = el.type || el.getAttribute("type");
      const props = dom.reactProps(el);
      if (type === "checkbox" || type === "radio") {
        const checked =
          el.checked !== undefined
            ? el.checked
            : Boolean(props?.checked ?? props?.defaultChecked);
        if (checked) this.append(name, String(el.value ?? props?.value ?? ""));
      } else {
        this.append(name, String(el.value ?? props?.value ?? ""));
      }
    }
  }
}

test("isIssuedCredentialAccessible and blockAgentContextNavigation enforce exact issued workspace scopes and state-only org switches", async (t) => {
  const { vite } = await lifecycleHarness(t);
  const { isIssuedCredentialAccessible, remoteMcpEndpoint } =
    await vite.ssrLoadModule("/src/pages/Credentials.tsx");
  const { blockAgentContextNavigation } =
    await vite.ssrLoadModule("/src/routes.ts");

  assert.equal(
    remoteMcpEndpoint("https://app.example.test"),
    "https://app.example.test/api/mcp",
  );
  assert.equal(remoteMcpEndpoint(""), "/api/mcp");

  const baseSession = {
    account_id: accountId,
    organizations: [
      makeOrg(orgAId, "Alpha", "admin", [
        makeWs(ws1Id, "W1", "admin"),
        makeWs(ws2Id, "W2", "member"),
        makeWs(ws3Id, "W3", "admin"),
      ]),
    ],
  };
  const issued = {
    account: accountId,
    organizationId: orgAId,
    workspaces: [
      { workspace_id: ws1Id, scope: "write" },
      { workspace_id: ws2Id, scope: "read" },
    ],
  };
  assert.equal(isIssuedCredentialAccessible(issued, baseSession), true);

  // Removing an unrelated workspace W3 keeps reveal accessible.
  assert.equal(
    isIssuedCredentialAccessible(issued, {
      ...baseSession,
      organizations: [
        makeOrg(orgAId, "Alpha", "admin", [
          makeWs(ws1Id, "W1", "admin"),
          makeWs(ws2Id, "W2", "member"),
        ]),
      ],
    }),
    true,
  );

  // Removing issued workspace W1 while keeping W2 revokes reveal immediately.
  assert.equal(
    isIssuedCredentialAccessible(issued, {
      ...baseSession,
      organizations: [
        makeOrg(orgAId, "Alpha", "admin", [makeWs(ws2Id, "W2", "member")]),
      ],
    }),
    false,
  );

  // Demoting W1 to viewer when W1 was issued with write revokes reveal immediately.
  assert.equal(
    isIssuedCredentialAccessible(issued, {
      ...baseSession,
      organizations: [
        makeOrg(orgAId, "Alpha", "admin", [
          makeWs(ws1Id, "W1", "viewer"),
          makeWs(ws2Id, "W2", "member"),
        ]),
      ],
    }),
    false,
  );

  // Demoting W2 to viewer when W2 was issued with read keeps reveal accessible.
  assert.equal(
    isIssuedCredentialAccessible(issued, {
      ...baseSession,
      organizations: [
        makeOrg(orgAId, "Alpha", "admin", [
          makeWs(ws1Id, "W1", "admin"),
          makeWs(ws2Id, "W2", "viewer"),
        ]),
      ],
    }),
    true,
  );

  // Suspending the org or switching accounts revokes reveal immediately.
  assert.equal(
    isIssuedCredentialAccessible(issued, {
      ...baseSession,
      organizations: [
        makeOrg(
          orgAId,
          "Alpha",
          "admin",
          [makeWs(ws1Id, "W1", "admin"), makeWs(ws2Id, "W2", "member")],
          true,
        ),
      ],
    }),
    false,
  );
  assert.equal(
    isIssuedCredentialAccessible(issued, {
      ...baseSession,
      account_id: "other-account",
    }),
    false,
  );

  // blockAgentContextNavigation catches same-path /account state-only org switches,
  // including entries opened via Workspace returnTo state without organizationId.
  const orgScope = {
    tenancy: "multi_organization",
    organizations: [
      makeOrg(orgAId, "Alpha", "admin", [makeWs(ws1Id, "W1", "admin")]),
      makeOrg(orgBId, "Bravo", "member", [makeWs(ws3Id, "W3", "member")]),
    ],
    account: accountId,
    recent: ws1Id,
  };
  const attempt = (fromState, toState) => ({
    currentLocation: { pathname: "/account", search: "", state: fromState },
    nextLocation: { pathname: "/account", search: "", state: toState },
  });
  // Clean state never blocks A -> B.
  assert.equal(
    blockAgentContextNavigation(
      attempt(
        { account: accountId, organizationId: orgAId },
        { account: accountId, organizationId: orgBId },
      ),
      false,
      false,
      [],
      orgScope,
    ),
    false,
  );
  // Dirty or locked blocks A -> B, stateless (orgA) -> orgB, orgB -> stateless, and returnTo-orgB -> orgA.
  assert.equal(
    blockAgentContextNavigation(
      attempt(null, { account: accountId, organizationId: orgBId }),
      false,
      true,
      [],
      orgScope,
    ),
    true,
  );
  assert.equal(
    blockAgentContextNavigation(
      attempt({ account: accountId, organizationId: orgBId }, null),
      false,
      true,
      [],
      orgScope,
    ),
    true,
  );
  assert.equal(
    blockAgentContextNavigation(
      attempt(
        {
          account: accountId,
          returnTo: `/${orgBId}/${ws3Id}/boards`,
        },
        { account: accountId, organizationId: orgAId },
      ),
      false,
      true,
      [],
      orgScope,
    ),
    true,
  );
  assert.equal(
    blockAgentContextNavigation(
      attempt(
        { account: accountId, organizationId: orgAId },
        { account: accountId, organizationId: orgBId },
      ),
      true,
      false,
      [],
      orgScope,
    ),
    true,
  );
  // Clicking already-active orgA (stateless -> explicit orgA) does NOT spuriously block.
  assert.equal(
    blockAgentContextNavigation(
      attempt(null, { account: accountId, organizationId: orgAId }),
      false,
      true,
      [],
      orgScope,
    ),
    false,
  );
});

test("Credentials reveal translates titles, shows Remote MCP endpoint & separate setup_id, guards Esc/close/Back, closes directly on Done, and clears immediately on issued workspace loss", async (t) => {
  const dom = createTestDom();
  const orgWithTwo = makeOrg(orgAId, "Alpha", "admin", [
    makeWs(ws1Id, "W1", "admin"),
    makeWs(ws2Id, "W2", "admin"),
  ]);
  let currentSession = {
    account_id: accountId,
    display_name: "Alex Chen",
    email: "alex@example.test",
    avatar_url: null,
    csrf_token: "csrf-fixture",
    must_change_password: false,
    organizations: [orgWithTwo],
  };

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
      navigator: { userAgent: "Mozilla/5.0" },
      fetch: async (request) => {
        const path = new URL(request.url).pathname;
        if (path.endsWith("/auth/session"))
          return Response.json(currentSession);
        if (path.endsWith("/oauth-grants")) return Response.json([]);
        if (path.endsWith("/pat-credentials"))
          return Response.json({ pats: [], pending_codes: [] });
        if (path.endsWith("/api/browser/pats") && request.method === "POST") {
          const body = await request.json();
          return Response.json(
            {
              token: syntheticMcpSecret,
              pat: {
                id: "0194f320-7001-7000-8000-000000000000",
                organization_id: orgAId,
                label: body.label,
                surface: body.surface,
                workspaces: body.workspaces,
                expires_at: body.expires_at,
                setup_id: null,
              },
            },
            { status: 201 },
          );
        }
        if (
          path.endsWith("/api/browser/pat-exchange-codes") &&
          request.method === "POST"
        ) {
          const body = await request.json();
          return Response.json(
            {
              code: syntheticExchangeCode,
              exchange: {
                setup_id: setupUuid,
                organization_id: orgAId,
                label: body.label,
                surface: body.surface,
                workspaces: body.workspaces,
                expires_at: "2026-12-27T09:00:00Z",
                pat_expires_at: body.expires_at,
              },
            },
            { status: 201 },
          );
        }
        return Response.json({});
      },
    },
    { dom },
  );

  const { queryClient, revalidateSession } = await vite.ssrLoadModule(
    "/src/api/session.ts",
  );
  const { Credentials } = await vite.ssrLoadModule(
    "/src/pages/Credentials.tsx",
  );
  const { NavigationGuard, useShellGuard } = await vite.ssrLoadModule(
    "/src/shell/NavigationGuard.tsx",
  );

  await revalidateSession();

  let updateHostSession;
  function Host() {
    const [sessionState, setSessionState] = useState(currentSession);
    updateHostSession = setSessionState;
    const guard = useShellGuard(false);
    return h(
      NavigationGuard,
      { guard },
      h(Credentials, {
        session: sessionState,
        org: sessionState.organizations[0],
      }),
    );
  }

  const router = createMemoryRouter(
    [
      { path: "/account/credentials", element: h(Host) },
      { path: "/other", element: h("div", null, "Other page") },
    ],
    { initialEntries: ["/account/credentials"] },
  );
  const renderHost = () =>
    act(() =>
      root.render(
        h(
          QueryClientProvider,
          { client: queryClient },
          h(RouterProvider, { router }),
        ),
      ),
    );

  const findButton = (label, scope = dom.container) =>
    dom.findAll(
      scope,
      (el) => el.tagName === "BUTTON" && el.textContent === label,
    )[0];

  try {
    await renderHost();
    await act(async () => {
      await turn();
    });

    // Credentials page displays copyable <origin>/api/mcp and OAuth vs fixed key guidance.
    assert.match(dom.container.textContent, /\/api\/mcp/);
    assert.match(dom.container.textContent, /OAuth-capable MCP clients/);

    // 1. Issue MCP API key scoped to W1.
    await act(async () => {
      dom.reactProps(findButton("Create credential")).onClick();
      await turn();
    });
    const dialog = () =>
      dom.findAll(dom.container, (el) => el.tagName === "DIALOG")[0];
    const labelInput = dom.findAll(
      dialog(),
      (el) =>
        el.tagName === "INPUT" &&
        (el.name === "label" || el.getAttribute("name") === "label"),
    )[0];
    labelInput.value = "Desktop MCP";
    const w1Box = dom.findAll(
      dialog(),
      (el) => el.tagName === "INPUT" && el.type === "checkbox",
    )[0];
    await act(async () => {
      dom.reactProps(w1Box).onChange({ target: { checked: true } });
      await turn();
    });
    const form = dom.findAll(dialog(), (el) => el.tagName === "FORM")[0];
    await act(async () => {
      dom.reactProps(form).onSubmit({
        preventDefault() {},
        currentTarget: form,
      });
      await turn();
    });

    // Title MUST be translated ("MCP API key", never raw "credential.issueMcp").
    assert.match(dialog().textContent, /MCP API key/);
    assert.doesNotMatch(dialog().textContent, /credential\.issueMcp/);
    assert.match(dialog().textContent, new RegExp(syntheticMcpSecret));
    assert.match(dialog().textContent, /\/api\/mcp/);

    // Zero persistence in Web Storage.
    assert.equal(
      JSON.stringify(globalThis.localStorage ?? {}).includes(
        syntheticMcpSecret,
      ),
      false,
    );
    assert.equal(
      JSON.stringify(globalThis.sessionStorage ?? {}).includes(
        syntheticMcpSecret,
      ),
      false,
    );

    // Pressing Esc (keydown before Chromium CloseWatcher) opens close confirmation instead of closing!
    let escPrevented = false;
    let escStopped = false;
    await act(async () => {
      dom.reactProps(dialog()).onKeyDown({
        key: "Escape",
        defaultPrevented: false,
        nativeEvent: { isComposing: false },
        currentTarget: dialog(),
        stopPropagation() {
          escStopped = true;
        },
        preventDefault() {
          escPrevented = true;
        },
      });
      await turn();
    });
    assert.equal(escPrevented, true);
    assert.equal(escStopped, true);
    assert.match(
      dialog().textContent,
      /This one-time token will not be shown again/,
    );
    // Cancel keeps secret visible!
    await act(async () => {
      dom.reactProps(findButton("Cancel", dialog())).onClick();
      await turn();
    });
    assert.match(dialog().textContent, new RegExp(syntheticMcpSecret));
    assert.doesNotMatch(
      dialog().textContent,
      /This one-time token will not be shown again/,
    );

    // Native cancel event (e.g. non-Escape CloseWatcher) also opens close confirmation!
    await act(async () => {
      dom.reactProps(dialog()).onCancel({
        target: dialog(),
        currentTarget: dialog(),
        stopPropagation() {},
        preventDefault() {},
      });
      await turn();
    });
    assert.match(
      dialog().textContent,
      /This one-time token will not be shown again/,
    );
    // Cancel keeps secret visible!
    await act(async () => {
      dom.reactProps(findButton("Cancel", dialog())).onClick();
      await turn();
    });
    assert.match(dialog().textContent, new RegExp(syntheticMcpSecret));

    // Navigating away via router is blocked by NavigationGuard!
    await act(async () => {
      void router.navigate("/other");
      await turn();
    });
    assert.equal(router.state.location.pathname, "/account/credentials");
    const dialogs = dom.findAll(dom.container, (el) => el.tagName === "DIALOG");
    assert.equal(dialogs.length, 2, "NavigationGuard discard dialog appears");
    const discardDialog = dialogs[1];
    assert.match(
      discardDialog.textContent,
      /This one-time token will not be shown again/,
    );
    // Cancel navigation guard keeps reveal open!
    await act(async () => {
      dom.reactProps(findButton("Cancel", discardDialog)).onClick();
      await turn();
    });
    assert.match(dom.container.textContent, new RegExp(syntheticMcpSecret));

    // Removing W1 while keeping W2 IMMEDIATELY clears reveal without confirmation!
    currentSession = {
      ...currentSession,
      organizations: [
        makeOrg(orgAId, "Alpha", "admin", [makeWs(ws2Id, "W2", "admin")]),
      ],
    };
    await revalidateSession();
    await act(async () => {
      updateHostSession(currentSession);
      await turn();
    });
    assert.doesNotMatch(
      dom.container.textContent,
      new RegExp(syntheticMcpSecret),
      "plaintext MUST vanish immediately when issued workspace W1 is removed",
    );
    assert.equal(
      dom.findAll(dom.container, (el) => el.tagName === "DIALOG").length,
      0,
      "access loss closes without confirmation dialog",
    );

    // 2. Issue CLI sign-in code -> CLI command and setup_id are shown separately, and Done closes directly.
    await act(async () => {
      dom.reactProps(findButton("Create credential")).onClick();
      await turn();
    });
    const codeDialog = () =>
      dom.findAll(dom.container, (el) => el.tagName === "DIALOG")[0];
    // Switch credential type to CLI sign-in code via Select option.
    const trigger = dom.findAll(
      codeDialog(),
      (el) =>
        el.tagName === "BUTTON" &&
        el.getAttribute("aria-haspopup") === "listbox",
    )[0];
    await act(async () => {
      dom.reactProps(trigger).onClick();
      await turn();
    });
    const codeOption = dom.findAll(
      codeDialog(),
      (el) =>
        el.getAttribute("role") === "option" &&
        (el.textContent ?? "").includes("CLI sign-in code"),
    )[0];
    await act(async () => {
      dom.reactProps(codeOption).onClick();
      await turn();
    });
    const codeLabelInput = dom.findAll(
      codeDialog(),
      (el) =>
        el.tagName === "INPUT" &&
        (el.name === "label" || el.getAttribute("name") === "label"),
    )[0];
    codeLabelInput.value = "Laptop CLI";
    const w2Box = dom.findAll(
      codeDialog(),
      (el) => el.tagName === "INPUT" && el.type === "checkbox",
    )[0];
    await act(async () => {
      dom.reactProps(w2Box).onChange({ target: { checked: true } });
      await turn();
    });
    const codeForm = dom.findAll(
      codeDialog(),
      (el) => el.tagName === "FORM",
    )[0];
    await act(async () => {
      dom.reactProps(codeForm).onSubmit({
        preventDefault() {},
        currentTarget: codeForm,
      });
      await turn();
    });

    const codeBlocks = dom.findAll(codeDialog(), (el) => el.tagName === "CODE");
    const cliCodeBlock = codeBlocks.find((el) =>
      (el.textContent ?? "").includes(syntheticExchangeCode),
    );
    const setupIdBlock = codeBlocks.find((el) =>
      (el.textContent ?? "").includes(setupUuid),
    );
    assert.ok(cliCodeBlock, "CLI exchange command block rendered");
    assert.ok(setupIdBlock, "Separate Setup ID block rendered");
    assert.notEqual(
      cliCodeBlock,
      setupIdBlock,
      "CLI command and setup_id MUST be rendered in separate blocks",
    );
    assert.equal(
      (cliCodeBlock.textContent ?? "").includes(setupUuid),
      false,
      "CLI command must not concatenate setup_id",
    );

    // Done button closes directly without a confirmation dialog!
    await act(async () => {
      dom.reactProps(findButton("Done", codeDialog())).onClick();
      await turn();
    });
    assert.equal(
      dom.findAll(dom.container, (el) => el.tagName === "DIALOG").length,
      0,
    );
  } finally {
    await act(() => root.unmount());
    router.dispose();
    queryClient.clear();
  }
});

test("/account org switch and Back/Forward enforce dirty draft & pending locks, preserve draft on Cancel, and exit cleanly on access loss", async (t) => {
  const dom = createTestDom();
  const orgA = makeOrg(orgAId, "Alpha Team", "owner", [
    makeWs(ws1Id, "Studio", "admin"),
  ]);
  const orgB = makeOrg(orgBId, "Bravo Labs", "member", []);
  let currentSession = {
    account_id: accountId,
    display_name: "Alex Chen",
    email: "alex@example.test",
    avatar_url: null,
    csrf_token: "csrf-fixture",
    must_change_password: false,
    organizations: [orgA, orgB],
  };
  const capabilities = {
    auth_owlauth: false,
    auth_local_password: false,
    auth_local_signup: false,
    tenancy_mode: "multi_organization",
    space_files_enabled: false,
    surfaces: [],
    notices: [],
    organization_badges: [],
    web_push_vapid_public_key: null,
  };
  let patchGate = null;

  dom.window.navigator = { userAgent: "Mozilla/5.0" };
  dom.window.matchMedia = () => ({
    matches: false,
    addEventListener() {},
    removeEventListener() {},
  });

  const { vite, root } = await lifecycleHarness(
    t,
    {
      HTMLElement: dom.HTMLElement,
      CSS: { supports: () => false },
      navigator: dom.window.navigator,
      fetch: async (request) => {
        const path = new URL(request.url).pathname;
        if (path.endsWith("/notification-preferences"))
          return Response.json({ appear_offline: false });
        if (path.endsWith("/api/browser/me") && request.method === "PATCH") {
          if (patchGate) await patchGate.promise;
          return new Response(null, { status: 204 });
        }
        if (path.endsWith("/auth/session"))
          return Response.json(currentSession);
        return Response.json({});
      },
    },
    { dom },
  );

  const { queryClient, revalidateSession } = await vite.ssrLoadModule(
    "/src/api/session.ts",
  );
  await revalidateSession();
  const { SettingsExperience } = await vite.ssrLoadModule(
    "/src/pages/SettingsExperience.tsx",
  );
  const { resolveSettings, settingsEntry } =
    await vite.ssrLoadModule("/src/routes.ts");

  let updateRouteSession;
  function RouteHost() {
    const [sessionState, setSessionState] = useState(currentSession);
    updateRouteSession = setSessionState;
    const loc = useLocation();
    const resolution = resolveSettings(
      loc.pathname,
      loc.search,
      "multi_organization",
      sessionState.organizations,
      ws1Id,
      settingsEntry(
        "multi_organization",
        sessionState.organizations,
        sessionState.account_id,
        loc.state,
      ).org,
    );
    if (!resolution) return h("div", null, "No settings");
    return h(SettingsExperience, {
      resolution,
      session: sessionState,
      capabilities,
      recent: ws1Id,
    });
  }

  const router = createMemoryRouter([{ path: "*", element: h(RouteHost) }], {
    initialEntries: [
      {
        pathname: "/account",
        state: { account: accountId, organizationId: orgAId },
      },
    ],
  });
  const renderApp = () =>
    act(() =>
      root.render(
        h(
          QueryClientProvider,
          { client: queryClient },
          h(RouterProvider, { router }),
        ),
      ),
    );

  const findButton = (label, scope = dom.container) =>
    dom.findAll(
      scope,
      (el) => el.tagName === "BUTTON" && el.textContent === label,
    )[0];

  const switchOrgViaCombobox = async (targetName) => {
    const combo = dom.findAll(
      dom.container,
      (el) =>
        el.tagName === "BUTTON" &&
        el.getAttribute("aria-label")?.startsWith("Switch Organization:"),
    )[0];
    assert.ok(combo, "Organization switcher combobox present");
    await act(async () => {
      dom.reactProps(combo).onClick();
      await turn();
    });
    const opt = dom.findAll(
      dom.container,
      (el) =>
        el.getAttribute("role") === "option" && el.textContent === targetName,
    )[0];
    assert.ok(opt, `Organization option ${targetName} present`);
    await act(async () => {
      dom.reactProps(opt).onClick();
      await turn();
    });
  };

  try {
    await renderApp();
    await act(async () => {
      await turn();
    });

    // Click Edit and enter a dirty display name draft on Org A.
    await act(async () => {
      dom.reactProps(findButton("Edit")).onClick();
      await turn();
    });
    const nameInput = () =>
      dom.findAll(
        dom.container,
        (el) =>
          el.tagName === "INPUT" &&
          el.getAttribute("aria-label") === "Display name",
      )[0];
    await act(async () => {
      dom.reactProps(nameInput()).onChange({
        currentTarget: { value: "Alex Draft A" },
      });
      await turn();
    });
    assert.equal(nameInput().value, "Alex Draft A");

    // 1. Switch Org A -> Org B while dirty -> confirmation dialog appears; Cancel preserves draft!
    await switchOrgViaCombobox("Bravo Labs");
    const discardDialog = dom.findAll(
      dom.container,
      (el) => el.tagName === "DIALOG",
    )[0];
    assert.ok(
      discardDialog,
      "Switching Org A -> B on /account with dirty draft MUST prompt before discarding",
    );
    await act(async () => {
      dom.reactProps(findButton("Cancel", discardDialog)).onClick();
      await turn();
    });
    assert.equal(router.state.location.state?.organizationId, orgAId);
    assert.equal(
      nameInput().value,
      "Alex Draft A",
      "Cancel MUST preserve the edited profile draft",
    );

    // 2. Switch Org A -> Org B and click Discard -> commits switch to Org B.
    await switchOrgViaCombobox("Bravo Labs");
    const discardDialog2 = dom.findAll(
      dom.container,
      (el) => el.tagName === "DIALOG",
    )[0];
    await act(async () => {
      dom.reactProps(findButton("Discard changes", discardDialog2)).onClick();
      await turn();
    });
    assert.equal(router.state.location.state?.organizationId, orgBId);

    // 3. Edit draft on Org B, then browser Back to Org A -> blocked; Cancel preserves Org B draft!
    await act(async () => {
      dom.reactProps(findButton("Edit")).onClick();
      await turn();
    });
    await act(async () => {
      dom.reactProps(nameInput()).onChange({
        currentTarget: { value: "Alex Draft B" },
      });
      await turn();
    });
    await act(async () => {
      void router.navigate(-1);
      await turn();
    });
    const backDialog = dom.findAll(
      dom.container,
      (el) => el.tagName === "DIALOG",
    )[0];
    assert.ok(
      backDialog,
      "Browser Back between /account org states MUST prompt when dirty",
    );
    await act(async () => {
      dom.reactProps(findButton("Cancel", backDialog)).onClick();
      await turn();
    });
    assert.equal(router.state.location.state?.organizationId, orgBId);
    assert.equal(nameInput().value, "Alex Draft B");

    // 4. While Profile save is pending (locked), browser Back is blocked WITHOUT a discard dialog!
    patchGate = Promise.withResolvers();
    const profileForm = dom.findAll(
      dom.container,
      (el) => el.tagName === "FORM",
    )[0];
    await act(async () => {
      dom.reactProps(profileForm).onSubmit({ preventDefault() {} });
      await turn();
    });
    await act(async () => {
      void router.navigate(-1);
      await turn();
    });
    assert.equal(router.state.location.state?.organizationId, orgBId);
    assert.equal(
      dom.findAll(dom.container, (el) => el.tagName === "DIALOG").length,
      0,
      "Pending save blocks navigation without opening discard confirmation",
    );
    patchGate.resolve();
    await act(async () => {
      await turn();
    });

    // 5. Access loss (Org B removed from session while editing) updates cleanly WITHOUT confirmation!
    await act(async () => {
      dom.reactProps(findButton("Edit")).onClick();
      await turn();
    });
    await act(async () => {
      dom.reactProps(nameInput()).onChange({
        currentTarget: { value: "Unsaved Before Loss" },
      });
      await turn();
    });
    currentSession = { ...currentSession, organizations: [orgA] };
    await revalidateSession();
    await act(async () => {
      updateRouteSession(currentSession);
      await turn();
    });
    assert.equal(
      dom.findAll(dom.container, (el) => el.tagName === "DIALOG").length,
      0,
      "Access loss MUST NOT trigger discard confirmation",
    );
  } finally {
    await act(() => root.unmount());
    router.dispose();
    queryClient.clear();
  }
});

test("Empty-workspace Organization B entry screen shows Org B name, preserves Org B on Account & theme, and exposes only Org B authorized entries", async (t) => {
  const dom = createTestDom();
  const orgA = makeOrg(orgAId, "Alpha Team", "owner", [
    makeWs(ws1Id, "Alpha Studio", "admin"),
  ]);
  const orgB = makeOrg(orgBId, "Bravo Labs", "member", []);
  const session = {
    account_id: accountId,
    display_name: "Alex Chen",
    email: "alex@example.test",
    avatar_url: null,
    csrf_token: "csrf-fixture",
    must_change_password: false,
    organizations: [orgA, orgB],
  };
  const capabilities = {
    auth_owlauth: false,
    auth_local_password: false,
    auth_local_signup: false,
    tenancy_mode: "multi_organization",
    space_files_enabled: false,
    surfaces: [
      {
        surface_id: "billing",
        scope: "organization",
        scope_id: orgAId,
        slot: "navigation",
        label: "Alpha Billing",
        href: `/billing/orgs/${orgAId}`,
      },
      {
        surface_id: "billing",
        scope: "organization",
        scope_id: orgBId,
        slot: "navigation",
        label: "Bravo Billing",
        href: `/billing/orgs/${orgBId}`,
      },
    ],
    notices: [],
    organization_badges: [],
    web_push_vapid_public_key: null,
  };

  dom.document.cookie = "";
  const store = new Map();
  const sessionStorage = {
    getItem: (k) => (store.has(k) ? store.get(k) : null),
    setItem: (k, v) => {
      store.set(k, String(v));
    },
    removeItem: (k) => {
      store.delete(k);
    },
  };

  const { vite, root } = await lifecycleHarness(
    t,
    {
      HTMLElement: dom.HTMLElement,
      navigator: { userAgent: "Mozilla/5.0" },
      sessionStorage,
      fetch: async (request) => {
        const path = new URL(request.url).pathname;
        if (path.endsWith("/auth/session"))
          return Response.json({ ...session, capabilities });
        if (path.endsWith("/capabilities")) return Response.json(capabilities);
        if (path.endsWith("/notification-preferences"))
          return Response.json({ appear_offline: false });
        return Response.json({});
      },
    },
    { dom },
  );

  const { queryClient, revalidateSession } = await vite.ssrLoadModule(
    "/src/api/session.ts",
  );
  const { recentWorkspaceKey } = await vite.ssrLoadModule("/src/routes.ts");
  const { App } = await vite.ssrLoadModule("/src/App.tsx");

  // Seed recent workspace pointing to Org A so we prove Account & theme preserves Org B!
  sessionStorage.setItem(recentWorkspaceKey(accountId), ws1Id);
  await revalidateSession();

  const router = createMemoryRouter([{ path: "*", element: h(App) }], {
    initialEntries: [`/organization/${orgBId}`],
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
    await act(async () => {
      await turn();
    });

    // Shows Org B's name & accurate empty-workspace message, NEVER Org A workspaces or Org A Billing!
    assert.match(dom.container.textContent, /Bravo Labs/);
    assert.match(
      dom.container.textContent,
      /No readable Workspaces are available in Bravo Labs/,
    );
    assert.doesNotMatch(dom.container.textContent, /Alpha Studio/);
    assert.doesNotMatch(dom.container.textContent, /Alpha Billing/);
    assert.match(dom.container.textContent, /Bravo Billing/);

    // Member of Org B gets authorized Organization settings entry -> /organization/{orgB}/settings/machines (not admin-only general).
    const links = dom.findAll(dom.container, (el) => el.tagName === "A");
    const orgSettingsLink = links.find(
      (el) => el.textContent === "Organization settings",
    );
    assert.ok(orgSettingsLink);
    assert.equal(
      orgSettingsLink.getAttribute("href"),
      `/organization/${orgBId}/settings/machines`,
    );

    // Account & theme preserves Org B instead of falling back to recent Org A!
    const accountLink = links.find(
      (el) => el.textContent === "Account & theme",
    );
    assert.ok(accountLink);
    await act(async () => {
      dom.reactProps(accountLink).onClick({
        button: 0,
        preventDefault() {},
      });
      await turn();
    });
    assert.equal(router.state.location.pathname, "/account");
    assert.equal(router.state.location.state?.organizationId, orgBId);
  } finally {
    await act(() => root.unmount());
    router.dispose();
    queryClient.clear();
  }
});
