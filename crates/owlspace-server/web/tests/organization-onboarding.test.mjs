import { accountKey } from "../src/api/query-keys.ts";
import assert from "node:assert/strict";
import { test } from "node:test";
import { URL } from "node:url";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, createElement as h } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import {
  createMemoryRouter,
  MemoryRouter,
  RouterProvider,
  useLocation,
} from "react-router";
import { lifecycleHarness } from "./lifecycle-harness.mjs";

const words = {
  en: {
    organization: /Organization name/,
    workspace: /Workspace name \(optional\)/,
    hint: /Leave blank to use the Organization name/,
    welcome: /Welcome to OwlSpace/,
    invite: /Open the invitation link they sent you/,
    noOrganization: /No Organization access yet/,
  },
  zh: {
    organization: /组织名称/,
    workspace: /工作区名称（选填）/,
    hint: /留空时，工作区与组织同名/,
    welcome: /欢迎使用 OwlSpace/,
    invite: /请直接打开团队发给你的邀请链接/,
    noOrganization: /尚未加入组织/,
  },
};

function input(markup, name) {
  const match = markup.match(new RegExp(`<input[^>]+name="${name}"[^>]*>`));
  assert.ok(match, `${name} input is rendered`);
  return match[0];
}

for (const [locale, copy] of Object.entries(words)) {
  test(`${locale}: setup, the zero-Organization welcome, and the create dialog share naming fields`, async (t) => {
    const { vite } = await lifecycleHarness(t, {
      localStorage: {
        getItem: (key) => (key === "owlspace.locale" ? locale : null),
      },
    });
    const { App } = await vite.ssrLoadModule("/src/App.tsx");
    const { LocaleProvider } = await vite.ssrLoadModule(
      "/src/i18n/provider.tsx",
    );
    const { CreateOrganization } = await vite.ssrLoadModule(
      "/src/pages/Workspace.tsx",
    );
    const client = new QueryClient({
      defaultOptions: { queries: { gcTime: Infinity } },
    });
    t.after(() => client.clear());
    const account = {
      account_id: "account",
      display_name: "Studio North",
      organizations: [],
    };
    const render = (component, path) =>
      renderToStaticMarkup(
        h(
          QueryClientProvider,
          { client },
          h(
            LocaleProvider,
            null,
            h(RouterProvider, {
              router: createMemoryRouter([{ path: "*", element: component }], {
                initialEntries: [path],
              }),
            }),
          ),
        ),
      );
    const capabilities = (mode) => ({
      tenancy_mode: mode,
      auth_local_password: mode === "single_organization",
      surfaces: [
        {
          surface_id: "profile-tools",
          scope: "account",
          slot: "navigation",
          label: "Profile tools",
          href: "/profile-tools",
        },
        {
          surface_id: "activity-center",
          scope: "account",
          slot: "navigation",
          label: "Activity center",
          href: "/activity-center",
        },
        {
          surface_id: "other-org",
          scope: "organization",
          slot: "sidebar",
          scope_id: "not-this-organization",
          label: "Other organization",
          href: "/other-org",
        },
      ],
    });
    client.setQueryData(accountKey("session", "current", { epoch: 0 }), null);
    client.setQueryData(
      accountKey("capabilities", "discovery", {
        epoch: 0,
        authenticated: false,
      }),
      capabilities("single_organization"),
    );
    client.setQueryData(accountKey("setup", "status"), true);
    const setup = render(h(App), "/setup");
    for (const name of ["display_name", "email", "password"])
      assert.match(input(setup, name), /\brequired/);
    assert.doesNotMatch(input(setup, "organization_name"), /\brequired/);
    assert.match(input(setup, "organization_name"), /placeholder="OwlSpace"/);
    assert.match(input(setup, "workspace_name"), /placeholder="OwlSpace"/);

    client.setQueryData(
      accountKey("session", "current", { epoch: 0 }),
      account,
    );
    client.setQueryData(
      accountKey("capabilities", "discovery", {
        epoch: 0,
        authenticated: true,
      }),
      capabilities("multi_organization"),
    );
    const welcome = render(h(App), "/workspaces");
    assert.match(welcome, /Profile tools/);
    assert.match(welcome, /Activity center/);
    assert.doesNotMatch(welcome, /Other organization/);
    assert.match(welcome, copy.welcome);
    assert.match(welcome, copy.invite);
    assert.doesNotMatch(welcome, copy.noOrganization);
    assert.doesNotMatch(welcome, /<dialog/);
    assert.match(input(welcome, "organization_name"), /value="Studio North"/);
    assert.match(
      input(welcome, "workspace_name"),
      /placeholder="Studio North"/,
    );

    client.setQueryData(
      accountKey("capabilities", "discovery", {
        epoch: 0,
        authenticated: true,
      }),
      capabilities("single_organization"),
    );
    const fixed = render(h(App), "/workspaces");
    assert.match(fixed, copy.noOrganization);
    assert.doesNotMatch(fixed, /name="organization_name"/);

    const dialog = render(
      h(CreateOrganization, { open: true, close() {} }),
      "/workspaces",
    );
    assert.match(dialog, /<dialog/);
    assert.match(input(dialog, "organization_name"), /\brequired/);

    for (const markup of [setup, welcome, dialog]) {
      assert.match(markup, copy.organization);
      assert.match(markup, copy.workspace);
      assert.match(markup, copy.hint);
      assert.doesNotMatch(input(markup, "workspace_name"), /\brequired/);
      assert.match(input(markup, "workspace_name"), /aria-describedby/);
    }
  });
}

test("organization naming payload omits blank values and trims submitted names", async (t) => {
  const { vite } = await lifecycleHarness(t);
  const { organizationNames } = await vite.ssrLoadModule(
    "/src/components/OrganizationNameFields.tsx",
  );
  const data = new globalThis.FormData();
  data.set("organization_name", "  ");
  data.set("workspace_name", "\t");
  assert.deepEqual(organizationNames(data), {});
  data.set("organization_name", "  Studio North  ");
  assert.deepEqual(organizationNames(data), {
    organization_name: "Studio North",
  });
  data.set("workspace_name", " Research ");
  assert.deepEqual(organizationNames(data), {
    organization_name: "Studio North",
    workspace_name: "Research",
  });
});

const receipt = { organization_id: "team", default_workspace_id: "home" };
const empty = { account_id: "owner", csrf_token: "csrf", organizations: [] };
const confirmed = {
  ...empty,
  organizations: [
    {
      organization_id: "team",
      role: "owner",
      workspaces: [
        { workspace_id: "home", lifecycle: "active", effective_role: "admin" },
      ],
    },
  ],
};

async function creationHarness(t, readSession) {
  let flow;
  let path;
  let reads = 0;
  const posts = [];
  const opened = t.mock.fn();
  let cleanup;
  t.after(async () => cleanup?.());
  const { vite, root } = await lifecycleHarness(t, {
    async fetch(request) {
      const route = new URL(request.url).pathname;
      if (route === "/api/browser/organizations" && request.method === "POST") {
        assert.equal(request.headers.get("x-owlspace-csrf"), "csrf");
        posts.push(await request.json());
        return globalThis.Response.json(receipt, { status: 201 });
      }
      assert.equal(route, "/api/browser/auth/session");
      reads += 1;
      if (reads === 1) return globalThis.Response.json(empty);
      return readSession(request, reads);
    },
  });
  const session = await vite.ssrLoadModule("/src/api/session.ts");
  const { useOrganizationCreation } = await vite.ssrLoadModule(
    "/src/pages/Workspace.tsx",
  );
  function Probe() {
    flow = useOrganizationCreation({ onOpened: opened, replace: true });
    path = useLocation().pathname;
    return null;
  }
  await session.revalidateSession();
  await act(async () =>
    root.render(h(MemoryRouter, { initialEntries: ["/workspaces"] }, h(Probe))),
  );
  cleanup = async () => {
    await act(() => root.unmount());
    session.queryClient.clear();
  };
  return {
    session,
    opened,
    posts,
    get path() {
      return path;
    },
    get flow() {
      return flow;
    },
  };
}

test("organization creation replaces a pre-commit session read even when it resolves late", async (t) => {
  const old = Promise.withResolvers();
  const fresh = Promise.withResolvers();
  const sent = Promise.withResolvers();
  let preCommit;
  const harness = await creationHarness(t, (request, read) => {
    if (read === 2) {
      preCommit = request;
      return old.promise;
    }
    assert.equal(read, 3);
    assert.equal(request.cache, "no-store");
    assert.equal(request.signal.aborted, false);
    sent.resolve();
    return fresh.promise;
  });
  const stale = assert.rejects(harness.session.revalidateSession(), {
    name: "AbortError",
  });
  let submitted;
  await act(async () => {
    submitted = harness.flow.submit({ name: "Studio" });
    await sent.promise;
  });
  assert.equal(preCommit.signal.aborted, true);
  assert.equal(harness.flow.created, true);
  assert.equal(harness.flow.pending, true);
  assert.equal(harness.path, "/workspaces");
  assert.equal(harness.opened.mock.callCount(), 0);
  await act(async () => {
    fresh.resolve(globalThis.Response.json(confirmed));
    await submitted;
  });
  assert.equal(harness.path, "/team/home/boards");
  assert.equal(harness.opened.mock.callCount(), 1);
  old.resolve(globalThis.Response.json(empty));
  await stale;
  assert.deepEqual(
    harness.session.queryClient.getQueryData(
      accountKey("session", "current", { epoch: 0 }),
    ),
    confirmed,
  );
  assert.deepEqual(harness.posts, [{ name: "Studio" }]);
});

for (const failure of ["network failure", "missing Workspace"]) {
  test(`organization creation only retries opening the committed Workspace after ${failure}`, async (t) => {
    const harness = await creationHarness(t, (_request, read) => {
      if (read === 2) {
        if (failure === "network failure") throw new Error("offline");
        return globalThis.Response.json({
          ...empty,
          organizations: [{ ...confirmed.organizations[0], workspaces: [] }],
        });
      }
      assert.equal(read, 3);
      return globalThis.Response.json(confirmed);
    });
    await act(async () => harness.flow.submit({ name: "Studio" }));
    assert.equal(harness.flow.created, true);
    assert.equal(harness.flow.pending, false);
    assert.equal(
      harness.flow.error.key,
      "workspace.openCreatedOrganizationError",
    );
    assert.equal(harness.path, "/workspaces");
    assert.equal(harness.opened.mock.callCount(), 0);
    await act(async () => harness.flow.submit());
    assert.equal(harness.flow.error, null);
    assert.equal(harness.path, "/team/home/boards");
    assert.equal(harness.opened.mock.callCount(), 1);
    assert.deepEqual(harness.posts, [{ name: "Studio" }]);
  });
}
