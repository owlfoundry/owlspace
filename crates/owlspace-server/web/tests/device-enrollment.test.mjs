import assert from "node:assert/strict";
import { test } from "node:test";
import { setImmediate } from "node:timers/promises";
import { URL } from "node:url";
import { QueryClientProvider } from "@tanstack/react-query";
import { act, createElement as h, StrictMode, useState } from "react";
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
