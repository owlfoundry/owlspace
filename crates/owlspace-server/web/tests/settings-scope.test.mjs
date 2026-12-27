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
const ws1Id = "0194f320-2001-7000-8000-000000000000";
const ws2Id = "0194f320-2002-7000-8000-000000000000";
const ws3Id = "0194f320-2003-7000-8000-000000000000";
const accountId = "0194f320-9001-7000-8000-000000000000";
const setupUuid = "0194f320-8001-7000-8000-000000000000";

const syntheticMcpSecret = "owls_pat_synthetic_mcp_0001";
const syntheticExchangeCode = "owls_code_synthetic_cli_0002";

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

const baseCapabilities = (surfaces = []) => ({
  auth_owlauth: false,
  auth_local_password: false,
  auth_local_signup: false,
  tenancy_mode: "multi_organization",
  space_files_enabled: false,
  surfaces,
  notices: [],
  organization_badges: [],
  web_push_vapid_public_key: null,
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

async function flush(turns = 3) {
  await act(async () => {
    for (let i = 0; i < turns; i += 1) await setImmediate();
  });
}

async function waitFor(check, label, limit = 40) {
  for (let i = 0; i < limit; i += 1) {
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

test("issued credential scope checks and /account state-org blocker enforce exact authority boundaries", async (t) => {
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

  const issued = {
    account: accountId,
    organizationId: orgAId,
    workspaces: [
      { workspace_id: ws1Id, scope: "write" },
      { workspace_id: ws2Id, scope: "read" },
    ],
  };

  assert.equal(
    isIssuedCredentialAccessible(
      issued,
      makeSession([
        makeOrg(orgAId, "Alpha", "admin", [
          makeWs(ws1Id, "W1", "admin"),
          makeWs(ws2Id, "W2", "viewer"),
          makeWs(ws3Id, "W3", "member"),
        ]),
      ]),
    ),
    true,
  );
  // Removing unrelated W3 keeps the reveal accessible; removing W1, downgrading W1 write->read,
  // archiving W1, suspending org, or switching account immediately revokes it.
  assert.equal(
    isIssuedCredentialAccessible(
      issued,
      makeSession([
        makeOrg(orgAId, "Alpha", "admin", [
          makeWs(ws1Id, "W1", "admin"),
          makeWs(ws2Id, "W2", "viewer"),
        ]),
      ]),
    ),
    true,
  );
  assert.equal(
    isIssuedCredentialAccessible(
      issued,
      makeSession([
        makeOrg(orgAId, "Alpha", "admin", [makeWs(ws2Id, "W2", "admin")]),
      ]),
    ),
    false,
  );
  assert.equal(
    isIssuedCredentialAccessible(
      issued,
      makeSession([
        makeOrg(orgAId, "Alpha", "admin", [
          makeWs(ws1Id, "W1", "viewer"),
          makeWs(ws2Id, "W2", "admin"),
        ]),
      ]),
    ),
    false,
  );
  assert.equal(
    isIssuedCredentialAccessible(
      issued,
      makeSession([
        makeOrg(orgAId, "Alpha", "admin", [
          makeWs(ws1Id, "W1", "admin", "archived"),
          makeWs(ws2Id, "W2", "admin"),
        ]),
      ]),
    ),
    false,
  );
  assert.equal(
    isIssuedCredentialAccessible(
      issued,
      makeSession([
        makeOrg(
          orgAId,
          "Alpha",
          "admin",
          [makeWs(ws1Id, "W1", "admin"), makeWs(ws2Id, "W2", "admin")],
          true,
        ),
      ]),
    ),
    false,
  );
  assert.equal(
    isIssuedCredentialAccessible(issued, {
      ...makeSession([
        makeOrg(orgAId, "Alpha", "admin", [
          makeWs(ws1Id, "W1", "admin"),
          makeWs(ws2Id, "W2", "admin"),
        ]),
      ]),
      account_id: "other-account",
    }),
    false,
  );

  // blockAgentContextNavigation resolves state org on /account identically to resolveSettings,
  // including Workspace returnTo entries without organizationId.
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
      attempt(
        { account: accountId, returnTo: `/${orgBId}/${ws3Id}/boards` },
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

test("Credentials reveal guards Esc/Back/leave, resets stale guard on W1 revocation, and separates CLI setup_id", async (t) => {
  const dom = createTestDom();
  installBrowserShims(dom);
  let currentSession = makeSession([
    makeOrg(orgAId, "Alpha", "admin", [
      makeWs(ws1Id, "W1", "admin"),
      makeWs(ws2Id, "W2", "admin"),
    ]),
  ]);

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

  let updateSession;
  let setPageDirty;
  let shellGuard;
  function Host() {
    const [sessionState, setSessionState] = useState(currentSession);
    const [dirtyState, setDirtyState] = useState(false);
    updateSession = setSessionState;
    setPageDirty = setDirtyState;
    const guard = useShellGuard(false, dirtyState);
    shellGuard = guard;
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

  const issueMcpForW1 = async () => {
    await waitFor(
      () => !!button(dom, "Create credential"),
      "Create credential button",
    );
    await act(async () => {
      dom.reactProps(button(dom, "Create credential")).onClick();
    });
    await waitFor(() => dialogs(dom).length === 1, "create dialog");
    const d = dialogs(dom)[0];
    const labelInput = dom.findAll(
      d,
      (el) =>
        el.tagName === "INPUT" &&
        (el.name === "label" || el.getAttribute("name") === "label"),
    )[0];
    labelInput.value = "Desktop MCP";
    const w1Box = dom.findAll(
      d,
      (el) => el.tagName === "INPUT" && el.type === "checkbox",
    )[0];
    await act(async () => {
      dom.reactProps(w1Box).onChange({ target: { checked: true } });
    });
    const form = dom.findAll(d, (el) => el.tagName === "FORM")[0];
    await act(async () => {
      dom.reactProps(form).onSubmit({
        preventDefault() {},
        currentTarget: form,
      });
    });
    await waitFor(
      () => dialogs(dom)[0]?.textContent.includes(syntheticMcpSecret),
      "MCP reveal",
    );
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
    await waitFor(
      () => dom.container.textContent.includes("/api/mcp"),
      "Remote MCP card",
    );
    assert.match(dom.container.textContent, /OAuth-capable MCP clients/);

    // 1. Issue MCP key for W1: translated title, Remote MCP endpoint, zero storage persistence.
    await issueMcpForW1();
    const revealDialog = () => dialogs(dom)[0];
    assert.match(revealDialog().textContent, /MCP API key/);
    assert.doesNotMatch(revealDialog().textContent, /credential\.issueMcp/);
    assert.match(revealDialog().textContent, /\/api\/mcp/);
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

    // Esc keydown (before Chromium CloseWatcher) prompts instead of closing; Cancel preserves plaintext.
    let escPrevented = false;
    let escStopped = false;
    await act(async () => {
      dom.reactProps(revealDialog()).onKeyDown({
        key: "Escape",
        defaultPrevented: false,
        nativeEvent: { isComposing: false },
        currentTarget: revealDialog(),
        stopPropagation() {
          escStopped = true;
        },
        preventDefault() {
          escPrevented = true;
        },
      });
    });
    assert.equal(escPrevented, true);
    assert.equal(escStopped, true);
    assert.match(
      revealDialog().textContent,
      /This one-time token will not be shown again/,
    );
    await act(async () => {
      dom.reactProps(button(dom, "Cancel", revealDialog())).onClick();
    });
    assert.match(revealDialog().textContent, new RegExp(syntheticMcpSecret));

    // Router navigation opens NavigationGuard confirmation; Cancel keeps reveal open.
    await act(async () => {
      void router.navigate("/other");
    });
    await waitFor(() => dialogs(dom).length === 2, "guard confirm dialog");
    assert.equal(router.state.location.pathname, "/account/credentials");
    await act(async () => {
      dom.reactProps(button(dom, "Cancel", dialogs(dom)[1])).onClick();
    });
    await waitFor(() => dialogs(dom).length === 1, "guard canceled");

    // Navigate again and KEEP the confirmation dialog open, then revoke W1 while W2 remains:
    // plaintext MUST clear, stale discard dialog MUST close, NO old navigation executes, and later nav works!
    await act(async () => {
      void router.navigate("/other");
    });
    await waitFor(() => dialogs(dom).length === 2, "guard confirm reopened");
    currentSession = makeSession([
      makeOrg(orgAId, "Alpha", "admin", [makeWs(ws2Id, "W2", "admin")]),
    ]);
    await revalidateSession();
    await act(async () => {
      updateSession(currentSession);
    });
    await waitFor(() => dialogs(dom).length === 0, "reveal and guard cleared");
    assert.doesNotMatch(
      dom.container.textContent,
      new RegExp(syntheticMcpSecret),
    );
    assert.equal(
      router.state.location.pathname,
      "/account/credentials",
      "revoking W1 MUST cancel blocked navigation instead of auto-executing it",
    );
    // Subsequent navigation must work cleanly without a stuck blocker.
    await act(async () => {
      await router.navigate("/other");
    });
    assert.equal(router.state.location.pathname, "/other");
    await act(async () => {
      await router.navigate("/account/credentials");
    });

    // Same-guard leave callback (e.g. sign out / external link) is also canceled without executing on W1 loss.
    currentSession = makeSession([
      makeOrg(orgAId, "Alpha", "admin", [
        makeWs(ws1Id, "W1", "admin"),
        makeWs(ws2Id, "W2", "admin"),
      ]),
    ]);
    await revalidateSession();
    await act(async () => {
      updateSession(currentSession);
    });
    await issueMcpForW1();
    let leaveRan = 0;
    await act(async () => {
      shellGuard.run(() => {
        leaveRan += 1;
      });
    });
    await waitFor(() => dialogs(dom).length === 2, "leave confirm dialog");
    currentSession = makeSession([
      makeOrg(orgAId, "Alpha", "admin", [makeWs(ws2Id, "W2", "admin")]),
    ]);
    await revalidateSession();
    await act(async () => {
      updateSession(currentSession);
    });
    await waitFor(() => dialogs(dom).length === 0, "leave confirm cleared");
    assert.equal(
      leaveRan,
      0,
      "pending leave callback MUST NOT run when last protected draft disappears",
    );

    // When another draft (pageDirty) remains active, revoking W1 clears plaintext
    // without dismissing the confirmation dialog, and clicking Discard still navigates.
    currentSession = makeSession([
      makeOrg(orgAId, "Alpha", "admin", [
        makeWs(ws1Id, "W1", "admin"),
        makeWs(ws2Id, "W2", "admin"),
      ]),
    ]);
    await revalidateSession();
    await act(async () => {
      updateSession(currentSession);
      setPageDirty(true);
    });
    await issueMcpForW1();
    await act(async () => {
      void router.navigate("/other");
    });
    await waitFor(
      () => dialogs(dom).length === 2,
      "guard dialog with second draft",
    );
    currentSession = makeSession([
      makeOrg(orgAId, "Alpha", "admin", [makeWs(ws2Id, "W2", "admin")]),
    ]);
    await revalidateSession();
    await act(async () => {
      updateSession(currentSession);
    });
    await waitFor(
      () =>
        dialogs(dom).length === 1 &&
        !dom.container.textContent.includes(syntheticMcpSecret),
      "plaintext cleared while guard dialog stays open for remaining draft",
    );
    await act(async () => {
      dom.reactProps(button(dom, "Discard changes", dialogs(dom)[0])).onClick();
    });
    assert.equal(router.state.location.pathname, "/other");
    await act(async () => {
      await router.navigate("/account/credentials");
    });
    await act(async () => {
      setPageDirty(false);
    });

    // 2. Issue CLI sign-in code: CLI command separated from non-secret Setup ID; Done closes directly.
    await act(async () => {
      dom.reactProps(button(dom, "Create credential")).onClick();
    });
    await waitFor(() => dialogs(dom).length === 1, "CLI create dialog");
    const trigger = dom.findAll(
      dialogs(dom)[0],
      (el) =>
        el.tagName === "BUTTON" &&
        el.getAttribute("aria-haspopup") === "listbox",
    )[0];
    await act(async () => {
      dom.reactProps(trigger).onClick();
    });
    const cliOpt = dom.findAll(
      dom.container,
      (el) =>
        el.getAttribute("role") === "option" &&
        el.textContent.includes("CLI sign-in code"),
    )[0];
    await act(async () => {
      dom.reactProps(cliOpt).onClick();
    });
    const d = dialogs(dom)[0];
    dom.findAll(
      d,
      (el) =>
        el.tagName === "INPUT" &&
        (el.name === "label" || el.getAttribute("name") === "label"),
    )[0].value = "CLI laptop";
    const w2Box = dom.findAll(
      d,
      (el) => el.tagName === "INPUT" && el.type === "checkbox",
    )[0];
    await act(async () => {
      dom.reactProps(w2Box).onChange({ target: { checked: true } });
    });
    const form = dom.findAll(d, (el) => el.tagName === "FORM")[0];
    await act(async () => {
      dom.reactProps(form).onSubmit({
        preventDefault() {},
        currentTarget: form,
      });
    });
    await waitFor(
      () => dialogs(dom)[0]?.textContent.includes(syntheticExchangeCode),
      "CLI reveal",
    );
    assert.match(dialogs(dom)[0].textContent, /CLI sign-in code/);
    assert.match(dialogs(dom)[0].textContent, new RegExp(setupUuid));
    const codes = dom
      .findAll(dialogs(dom)[0], (el) => el.tagName === "CODE")
      .map((el) => el.textContent);
    assert.ok(codes.some((c) => c.includes(syntheticExchangeCode)));
    assert.ok(codes.includes(setupUuid));
    assert.ok(
      !codes.some(
        (c) => c.includes(syntheticExchangeCode) && c.includes(setupUuid),
      ),
      "CLI exchange command and non-secret setup_id must be separate code blocks",
    );
    await act(async () => {
      dom.reactProps(button(dom, "Done", dialogs(dom)[0])).onClick();
    });
    assert.equal(dialogs(dom).length, 0);
  } finally {
    await act(() => root.unmount());
    router.dispose();
    queryClient.clear();
  }
});

test("/account org switches and Back/Forward enforce dirty & pending guards, preserve draft on Cancel, and exit cleanly on org loss", async (t) => {
  const dom = createTestDom();
  installBrowserShims(dom);
  const orgA = makeOrg(orgAId, "Alpha Team", "owner", [
    makeWs(ws1Id, "Studio", "admin"),
  ]);
  const orgB = makeOrg(orgBId, "Bravo Labs", "member", []);
  let currentSession = makeSession([orgA, orgB]);
  const capabilities = baseCapabilities();
  let patchGate = null;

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

  let updateSession;
  function RouteHost() {
    const [sessionState, setSessionState] = useState(currentSession);
    updateSession = setSessionState;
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
    return resolution
      ? h(SettingsExperience, {
          resolution,
          session: sessionState,
          capabilities,
          recent: ws1Id,
        })
      : h("div", null, "No settings");
  }

  const router = createMemoryRouter([{ path: "*", element: h(RouteHost) }], {
    initialEntries: [
      {
        pathname: "/account",
        state: { account: accountId, organizationId: orgAId },
      },
    ],
  });

  const nameInput = () =>
    dom.findAll(
      dom.container,
      (el) =>
        el.tagName === "INPUT" &&
        el.getAttribute("aria-label") === "Display name",
    )[0];

  const switchOrg = async (targetName) => {
    const combo = dom.findAll(
      dom.container,
      (el) =>
        el.tagName === "BUTTON" &&
        el.getAttribute("aria-label")?.startsWith("Switch Organization:"),
    )[0];
    await act(async () => {
      dom.reactProps(combo).onClick();
    });
    const opt = dom.findAll(
      dom.container,
      (el) =>
        el.getAttribute("role") === "option" && el.textContent === targetName,
    )[0];
    await act(async () => {
      dom.reactProps(opt).onClick();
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
    await waitFor(() => !!button(dom, "Edit"), "Profile Edit button");

    // 1. Dirty draft on Org A -> switch Org A -> B prompts; Cancel preserves draft.
    await act(async () => {
      dom.reactProps(button(dom, "Edit")).onClick();
    });
    await act(async () => {
      dom.reactProps(nameInput()).onChange({
        currentTarget: { value: "Alex Draft A" },
      });
    });
    await switchOrg("Bravo Labs");
    await waitFor(() => dialogs(dom).length === 1, "org switch discard dialog");
    await act(async () => {
      dom.reactProps(button(dom, "Cancel", dialogs(dom)[0])).onClick();
    });
    assert.equal(router.state.location.state?.organizationId, orgAId);
    assert.equal(nameInput().value, "Alex Draft A");

    // 2. Discard commits switch to Org B; browser Back while dirty on Org B also prompts & preserves on Cancel.
    await switchOrg("Bravo Labs");
    await waitFor(() => dialogs(dom).length === 1, "discard dialog 2");
    await act(async () => {
      dom.reactProps(button(dom, "Discard changes", dialogs(dom)[0])).onClick();
    });
    assert.equal(router.state.location.state?.organizationId, orgBId);
    await act(async () => {
      dom.reactProps(button(dom, "Edit")).onClick();
    });
    await act(async () => {
      dom.reactProps(nameInput()).onChange({
        currentTarget: { value: "Alex Draft B" },
      });
    });
    await act(async () => {
      void router.navigate(-1);
    });
    await waitFor(() => dialogs(dom).length === 1, "Back discard dialog");
    await act(async () => {
      dom.reactProps(button(dom, "Cancel", dialogs(dom)[0])).onClick();
    });
    assert.equal(router.state.location.state?.organizationId, orgBId);
    assert.equal(nameInput().value, "Alex Draft B");

    // 3. Pending Profile save blocks Back without opening a discard confirmation dialog.
    patchGate = Promise.withResolvers();
    const form = dom.findAll(dom.container, (el) => el.tagName === "FORM")[0];
    await act(async () => {
      dom.reactProps(form).onSubmit({ preventDefault() {} });
    });
    await act(async () => {
      void router.navigate(-1);
    });
    assert.equal(router.state.location.state?.organizationId, orgBId);
    assert.equal(dialogs(dom).length, 0);
    patchGate.resolve();
    await waitFor(() => !!button(dom, "Edit"), "save completed");

    // 4. Access loss (Org B removed while editing) updates cleanly without blocking confirmation.
    await act(async () => {
      dom.reactProps(button(dom, "Edit")).onClick();
    });
    await act(async () => {
      dom.reactProps(nameInput()).onChange({
        currentTarget: { value: "Unsaved Before Loss" },
      });
    });
    currentSession = makeSession([orgA]);
    await revalidateSession();
    await act(async () => {
      updateSession(currentSession);
    });
    assert.equal(dialogs(dom).length, 0);
  } finally {
    await act(() => root.unmount());
    router.dispose();
    queryClient.clear();
  }
});

test("Empty-workspace Organization B shows Org B name, preserves Org B on Account & theme, and exposes only Org B entries", async (t) => {
  const dom = createTestDom();
  dom.document.cookie = "";
  installBrowserShims(dom);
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

  const session = makeSession([
    makeOrg(orgAId, "Alpha Team", "owner", [
      makeWs(ws1Id, "Alpha Studio", "admin"),
    ]),
    makeOrg(orgBId, "Bravo Labs", "member", []),
  ]);
  const capabilities = baseCapabilities([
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
  ]);
  capabilities.organization_badges = [
    {
      organization_id: orgBId,
      label: "Growth",
      action_label: "Bravo Billing",
      action_href: `/billing/orgs/${orgBId}`,
    },
  ];

  const { vite, root } = await lifecycleHarness(
    t,
    {
      HTMLElement: dom.HTMLElement,
      navigator: dom.window.navigator,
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
    await waitFor(
      () => dom.container.textContent.includes("Bravo Labs"),
      "empty org B landing",
    );

    assert.match(
      dom.container.textContent,
      /No readable Workspaces are available in Bravo Labs/,
    );
    assert.doesNotMatch(dom.container.textContent, /Alpha Studio/);
    assert.doesNotMatch(dom.container.textContent, /Alpha Billing/);
    assert.match(dom.container.textContent, /Growth/);
    assert.equal(dom.container.textContent.match(/Bravo Billing/g)?.length, 1);

    const links = dom.findAll(dom.container, (el) => el.tagName === "A");
    const orgSettings = links.find(
      (el) => el.textContent === "Organization settings",
    );
    assert.equal(
      orgSettings?.getAttribute("href"),
      `/organization/${orgBId}/settings/machines`,
    );

    const accountLink = links.find(
      (el) => el.textContent === "Account & theme",
    );
    await act(async () => {
      dom.reactProps(accountLink).onClick({ button: 0, preventDefault() {} });
    });
    assert.equal(router.state.location.pathname, "/account");
    assert.equal(router.state.location.state?.organizationId, orgBId);
  } finally {
    await act(() => root.unmount());
    router.dispose();
    queryClient.clear();
  }
});
