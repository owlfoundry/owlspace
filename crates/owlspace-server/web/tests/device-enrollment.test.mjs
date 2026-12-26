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
    const enrollment = useLocalEnrollment(org.organization_id);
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
      const click = dom.reactProps(named(dom, "Register local device")).onClick;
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
      dom.reactProps(named(dom, "Register local device")).onClick();
      await turn();
    });
    assert.equal(requests.length, 2);
    await act(async () => {
      requests[1].resolve(
        Response.json({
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
  test(`the organization wizard follows the reissued scope: ${result}`, async (t) => {
    const dom = createTestDom();
    const orgId = "10000000-0000-4000-8000-000000000011";
    const a = "10000000-0000-4000-8000-000000000021";
    const b = "10000000-0000-4000-8000-000000000022";
    const machA = "10000000-0000-4000-8000-000000000031";
    const machB = "10000000-0000-4000-8000-000000000032";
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
      observed_runtime_capabilities: { harnesses: [] },
    });
    let machines = [];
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
          assert.match(path, /\/machine-enrollments$/);
          assert.equal(request.method, "POST");
          const { workspace_ids } = await request.json();
          issued.push(workspace_ids);
          return Response.json({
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
    const report = (row) =>
      act(async () => {
        machines = [...machines, row];
        queryClient.setQueryData(registrationKey, machines);
        await delay(0);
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
      assert.deepEqual(issued, [], "opening a deep link does not issue a code");
      await click(inDialog("Register local device"));
      assert.deepEqual(issued, [[a]]);
      await report(machine(machA, "Device A", [a]));
      assert.match(dialog().textContent, /Device A/);
      assert.ok(inDialog("Add Agent"));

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
        /Device A|fixture-code-1|Runtime reported/,
      );
      assert.equal(inDialog("Add Agent"), undefined);
      assert.equal(inDialog("Attach to Workspace"), undefined);

      await click(inDialog("Register with this workspace scope"));
      assert.deepEqual(issued, [[a], orgOnly ? [] : [b]]);
      assert.match(dialog().textContent, /fixture-code-2/);
      await report(
        machine(machB, "Device B", result === "attached" ? [b] : []),
      );
      assert.match(dialog().textContent, /Device B.*Runtime reported/);
      if (orgOnly) {
        assert.equal(inDialog("Add Agent"), undefined);
        assert.equal(inDialog("Attach to Workspace"), undefined);
        assert.doesNotMatch(
          dialog().textContent,
          /Attach this Machine to the Workspace/,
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
