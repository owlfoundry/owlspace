import { accountKey, workspaceKey } from "../src/api/query-keys.ts";
import assert from "node:assert/strict";
import { test } from "node:test";
import { act, createElement, useEffect, useState } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import {
  createMemoryRouter,
  MemoryRouter,
  RouterProvider,
  useLocation,
  useNavigate,
} from "react-router";
import { lifecycleHarness } from "./lifecycle-harness.mjs";
import { createTestDom } from "./test-dom.mjs";

test("Inbox keeps its two views while loading and distinguishes a failed refresh from an empty queue", async (t) => {
  const { vite } = await lifecycleHarness(t);
  const { Inbox } = await vite.ssrLoadModule("/src/pages/Inbox.tsx");
  const { queryClient, api } = await vite.ssrLoadModule("/src/api/session.ts");
  t.after(() => queryClient.clear());
  const render = () =>
    renderToStaticMarkup(
      createElement(
        QueryClientProvider,
        { client: queryClient },
        createElement(
          MemoryRouter,
          { initialEntries: ["/studio/inbox"] },
          createElement(Inbox, {
            org: { organization_id: "design" },
            workspace: { workspace_id: "studio" },
            tenancy: "single_organization",
            account: "alex",
          }),
        ),
      ),
    );
  const pending = render();
  assert.match(pending, /Archived/);
  assert.match(pending, /role="status"/);
  assert.doesNotMatch(pending, /caught up/);
  const query = queryClient.getQueryCache().find({
    queryKey: workspaceKey(
      { org: "design", workspace: "studio" },
      "inbox",
      "sections",
      { unreadOnly: false },
    ),
  });
  const get = t.mock.method(api, "GET", () => ({
    data: { sections: [], unread_group_count: 0 },
    response: new globalThis.Response(),
  }));
  await query.fetch();
  assert.match(render(), /all caught up/);
  get.mock.mockImplementation(() => ({
    response: new globalThis.Response(null, { status: 503 }),
  }));
  await assert.rejects(query.fetch());
  const failed = render();
  assert.match(failed, /Retry/);
  assert.doesNotMatch(failed, /caught up/);
});

test("a delayed successful discussion submit can close and select the result while its dialog is still pending", async (t) => {
  const { vite, root } = await lifecycleHarness(t);
  const { WorkNavigationGuard, useShellGuard } = await vite.ssrLoadModule(
    "/src/shell/NavigationGuard.tsx",
  );
  const { useNavigationLock } = await vite.ssrLoadModule(
    "/src/components/ui/navigation-lock.ts",
  );
  const { useAction } = await vite.ssrLoadModule(
    "/src/components/ui/action.ts",
  );
  let submit;
  let readGuard;

  function DialogAction({ section }) {
    const action = useAction();
    const navigate = useNavigate();
    // Dialog holds this lock when dismissible becomes false during submission.
    useNavigationLock(action.pending);
    submit = (response) =>
      action.run(async () => {
        const { id } = await response;
        // Both discussion flows close the query-string dialog before selecting.
        void navigate(`/${section}`, { replace: true });
        void navigate(`/${section}/${id}`);
      });
    return null;
  }

  function Work() {
    const { pathname } = useLocation();
    const section = pathname.split("/")[1];
    const guard = useShellGuard(false);
    readGuard = () => guard;
    return createElement(
      WorkNavigationGuard,
      { section, guard },
      createElement(DialogAction, { section }),
    );
  }

  const router = createMemoryRouter(
    [{ path: "*", element: createElement(Work) }],
    { initialEntries: ["/channels?new=1"] },
  );
  try {
    await act(async () =>
      root.render(createElement(RouterProvider, { router })),
    );
    for (const [section, id] of [
      ["channels", "created-channel"],
      ["dms", "opened-dm"],
    ]) {
      await act(async () => router.navigate(`/${section}?new=1`));
      const response = Promise.withResolvers();
      let completion;
      await act(async () => {
        completion = submit(response.promise);
      });
      assert.equal(router.state.location.search, "?new=1");
      assert.equal(readGuard().locked, false);
      await act(async () => {
        response.resolve({ id });
        await completion;
      });
      assert.equal(router.state.location.pathname, `/${section}/${id}`);
      assert.equal(router.state.location.search, "");
      assert.equal(readGuard().confirming, false);
    }
  } finally {
    await act(async () => root.unmount());
    router.dispose();
  }
});

test("a pending Agent action rejects Back without opening a discard prompt and keeps failure feedback on the route", async (t) => {
  const { vite, root } = await lifecycleHarness(t);
  const { WorkNavigationGuard, useShellGuard } = await vite.ssrLoadModule(
    "/src/shell/NavigationGuard.tsx",
  );
  const { useNavigationLock } = await vite.ssrLoadModule(
    "/src/components/ui/navigation-lock.ts",
  );
  const { useAction } = await vite.ssrLoadModule(
    "/src/components/ui/action.ts",
  );
  let action;
  let guard;
  function PendingDialog() {
    action = useAction();
    useNavigationLock(action.pending);
    return null;
  }
  function Agents() {
    guard = useShellGuard(false);
    return createElement(
      WorkNavigationGuard,
      { section: "agents", guard },
      createElement(PendingDialog),
    );
  }
  const router = createMemoryRouter(
    [
      { path: "/boards", element: null },
      { path: "/agents", element: createElement(Agents) },
    ],
    { initialEntries: ["/boards", "/agents"] },
  );
  try {
    await act(async () =>
      root.render(createElement(RouterProvider, { router })),
    );
    const response = Promise.withResolvers();
    let completion;
    await act(async () => {
      completion = action.run(() => response.promise);
    });
    assert.equal(guard.locked, true);
    await act(async () => router.navigate(-1));
    assert.equal(router.state.location.pathname, "/agents");
    assert.equal(guard.confirming, false);
    const failure = new Error("Unavailable");
    await act(async () => {
      response.reject(failure);
      await completion;
    });
    assert.equal(router.state.location.pathname, "/agents");
    assert.equal(action.error, failure);
    assert.equal(guard.locked, false);
    await act(async () => router.navigate(-1));
    assert.equal(router.state.location.pathname, "/boards");
  } finally {
    await act(async () => root.unmount());
    router.dispose();
  }
});

test("a verified Cloud binding draft guards same-machine switches and close, but not revert or successful save", async (t) => {
  const { vite, root } = await lifecycleHarness(t);
  const { useShellGuard } = await vite.ssrLoadModule(
    "/src/shell/NavigationGuard.tsx",
  );
  const { NavigationDraftContext } = await vite.ssrLoadModule(
    "/src/components/ui/navigation-lock.ts",
  );
  const { useBindingDraft } = await vite.ssrLoadModule(
    "/src/pages/cloud/BindingEditor.tsx",
  );
  const verified = {
    provider_kind: "a13n_service",
    remote_agent_id: "release",
    environment: { mode: "run_none" },
  };
  let guard;
  let binding;
  function VerifiedBinding() {
    binding = useBindingDraft(verified, true, true);
    return null;
  }
  function Agents() {
    guard = useShellGuard(false);
    // The browser renders the discard dialog; this test drives the same guard intents.
    return createElement(
      NavigationDraftContext,
      { value: guard.acquireDraft },
      createElement(VerifiedBinding),
    );
  }
  const router = createMemoryRouter(
    [{ path: "/agents", element: createElement(Agents) }],
    { initialEntries: ["/agents?machine=one"] },
  );
  try {
    await act(async () =>
      root.render(createElement(RouterProvider, { router })),
    );
    let selection = "release";
    await act(async () => binding.setApprove(false));
    await act(async () =>
      guard.run(() => {
        selection = "review";
      }),
    );
    assert.equal(selection, "release");
    assert.equal(guard.confirming, true);
    await act(async () => guard.cancel());
    assert.equal(guard.confirming, false);
    assert.equal(binding.approve, false);

    let closed = false;
    const close = () => {
      closed = true;
    };
    await act(async () => guard.run(close));
    assert.equal(guard.confirming, true);
    await act(async () => guard.cancel());
    assert.equal(closed, false);
    assert.equal(binding.approve, false);

    await act(async () => binding.setApprove(true));
    await act(async () =>
      guard.run(() => {
        selection = "review";
      }),
    );
    assert.equal(selection, "review");
    assert.equal(guard.confirming, false);

    await act(async () =>
      binding.set({ ...verified, remote_agent_id: "another" }),
    );
    await act(async () => binding.markSaved());
    await act(async () => guard.run(close));
    assert.equal(closed, true);
    assert.equal(guard.confirming, false);
  } finally {
    await act(async () => root.unmount());
    router.dispose();
  }
});

async function withWorkHistory(t, initialEntries, run) {
  const { vite, root } = await lifecycleHarness(t);
  const { useWorkHistory } = await vite.ssrLoadModule(
    "/src/shell/WorkHistory.tsx",
  );
  const scroller = { scrollTop: 0 };
  globalThis.document.getElementById = (id) =>
    id === "workspace-scroll" ? scroller : null;
  let history;
  let setScope;
  function Work() {
    const [scope, set] = useState(["owner", "org", "workspace"]);
    setScope = set;
    history = useWorkHistory(...scope);
    return null;
  }
  const router = createMemoryRouter(
    [{ path: "*", element: createElement(Work) }],
    { initialEntries },
  );
  try {
    await act(async () =>
      root.render(createElement(RouterProvider, { router })),
    );
    await run({
      router,
      scroller,
      history: () => history,
      setScope: (scope) => act(async () => setScope(scope)),
    });
  } finally {
    await act(async () => root.unmount());
    router.dispose();
  }
}

test("closing a card from a deep Inbox row and native Back restore the original entry, without a duplicate", async (t) => {
  await withWorkHistory(
    t,
    ["/files", "/inbox?unread=1&expanded=older-group"],
    async ({ router, scroller, history }) => {
      const source = router.state.location;
      scroller.scrollTop = 617;
      await act(async () =>
        history().open("/cards/card#comment-older", {
          kind: "inbox",
          noticeId: "older-notice",
          group: "older-group",
          groupPage: 1,
          noticePage: 2,
        }),
      );
      assert.equal(router.state.location.hash, "#comment-older");
      const card = router.state.location;
      await act(async () => assert.equal(history().back(), true));
      assert.equal(router.state.historyAction, "POP");
      assert.deepEqual(router.state.location, source);
      assert.deepEqual(history().restore, {
        kind: "inbox",
        noticeId: "older-notice",
        group: "older-group",
        groupPage: 1,
        noticePage: 2,
        scrollTop: 617,
      });
      await act(async () => router.navigate(-1));
      assert.equal(router.state.location.pathname, "/files");
      assert.equal(history().restore, undefined);
      await act(async () => router.navigate(1));
      assert.deepEqual(router.state.location, source);
      await act(async () => router.navigate(1));
      assert.deepEqual(router.state.location, card);
      await act(async () => router.navigate(-1));
      assert.deepEqual(router.state.location, source);
      assert.equal(history().restore.noticeId, "older-notice");
    },
  );
});

test("quick switch keeps Board directory state and clears private return context when identity or workspace changes", async (t) => {
  await withWorkHistory(
    t,
    [{ pathname: "/boards", state: { boardDirectory: true } }],
    async ({ router, history, setScope }) => {
      const directory = router.state.location;
      const query = "owner's private search";
      const open = () =>
        act(async () =>
          history().open("/cards/target", { kind: "search", query }),
        );
      assert.equal(history().back(), false);
      await open();
      assert.deepEqual(router.state.location.state, {
        workSource: directory.key,
      });
      await act(async () => assert.equal(history().back(), true));
      assert.deepEqual(router.state.location, directory);
      assert.deepEqual(history().restore, {
        kind: "search",
        query,
        scrollTop: 0,
      });
      await open();
      await setScope(["other", "org", "workspace"]);
      assert.equal(history().back(), false);
      await act(async () => router.navigate(-1));
      assert.deepEqual(router.state.location, directory);
      assert.equal(history().restore, undefined);

      await open();
      await setScope(["other", "org", "another-workspace"]);
      assert.equal(history().back(), false);
      await act(async () => router.navigate(-1));
      assert.equal(history().restore, undefined);
    },
  );
});

test("App preserves Board state across Card navigation and Back, and resets it in another Workspace", async (t) => {
  const first = "00000000-0000-4000-8000-000000000001";
  const second = "00000000-0000-4000-8000-000000000002";
  const board = "00000000-0000-4000-8000-000000000003";
  const initialPath = `/${first}/boards/${board}`;
  let view;
  function BoardProbe({ props, section }) {
    const [filter, setFilter] = useState("");
    const workspace = props.workspace.workspace_id;
    useEffect(() => {
      view = { section, workspace, filter, setFilter };
    }, [section, workspace, filter]);
    return null;
  }
  const { vite, root } = await lifecycleHarness(
    t,
    { BoardProbe },
    {
      dom: createTestDom(),
      plugins: [
        {
          name: "board-navigation-probe",
          load(id) {
            if (id.endsWith("/src/shell/AppShell.tsx"))
              return "export const AppShell = ({ children }) => children;";
            if (id.endsWith("/src/pages/Boards.tsx"))
              return "export const Boards = globalThis.BoardProbe;";
          },
        },
      ],
    },
  );
  const { App } = await vite.ssrLoadModule("/src/App.tsx");
  const { LocaleProvider } = await vite.ssrLoadModule("/src/i18n/provider.tsx");
  await vite.ssrLoadModule("/src/pages/Boards.tsx");
  const client = new QueryClient({
    defaultOptions: { queries: { refetchOnMount: false, gcTime: Infinity } },
  });
  client.setQueryData(accountKey("session", "current", { epoch: 0 }), {
    account_id: "owner",
    organizations: [
      {
        organization_id: "org",
        workspaces: [first, second].map((workspace_id) => ({
          workspace_id,
          lifecycle: "active",
        })),
      },
    ],
  });
  client.setQueryData(
    accountKey("capabilities", "discovery", { epoch: 0, authenticated: true }),
    {
      tenancy_mode: "single_organization",
    },
  );
  const router = createMemoryRouter(
    [{ path: "*", element: createElement(App) }],
    { initialEntries: [initialPath] },
  );
  try {
    await act(async () =>
      root.render(
        createElement(
          QueryClientProvider,
          { client },
          createElement(
            LocaleProvider,
            null,
            createElement(RouterProvider, { router }),
          ),
        ),
      ),
    );
    assert.equal(view.section, "boards");
    assert.equal(view.workspace, first);
    await act(async () => view.setFilter("assigned to me"));
    await act(async () => router.navigate(`/${first}/cards/by-number/42`));
    assert.equal(view.section, "cards");
    assert.equal(view.filter, "assigned to me");
    await act(async () => router.navigate(-1));
    assert.equal(router.state.location.pathname, initialPath);
    assert.equal(view.section, "boards");
    assert.equal(view.filter, "assigned to me");
    await act(async () => router.navigate(`/${second}/boards`));
    assert.equal(view.workspace, second);
    assert.equal(view.filter, "");
  } finally {
    await act(async () => root.unmount());
    router.dispose();
    client.clear();
  }
});
