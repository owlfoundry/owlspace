import assert from "node:assert/strict";
import { test } from "node:test";
import { act, createElement } from "react";
import {
  createMemoryRouter,
  RouterProvider,
  useLocation,
  useNavigate,
} from "react-router";
import { lifecycleHarness } from "./lifecycle-harness.mjs";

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
