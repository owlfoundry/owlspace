import { URL } from "node:url";
import assert from "node:assert/strict";
import { test } from "node:test";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { MemoryRouter, createMemoryRouter, RouterProvider } from "react-router";
import { createServer } from "vite";
import {
  safeReturn,
  resolveSettings,
  resolveWorkspace,
  agentsRedirect,
  agentsQuery,
  workspaceReturn,
  settingsQuery,
  settingsEntry,
  settingsWorkspace,
  blockAgentContextNavigation,
} from "../src/routes.ts";

const oid = "0194f320-0001-7000-8000-000000000000";
const wid = "0194f320-0002-7000-8000-000000000000";
const mid = "0194f320-0003-7000-8000-000000000000";
const other = "0194f320-0004-7000-8000-000000000000";
const fixture = (role, effective_role, lifecycle = "active") => [
  {
    organization_id: oid,
    role,
    workspaces: [{ workspace_id: wid, effective_role, lifecycle }],
  },
];
const modes = ["single_organization", "multi_organization"];
const paths = (mode) => {
  const multi = mode === "multi_organization";
  const work = multi ? `/${oid}/${wid}` : `/${wid}`;
  return {
    work,
    w: `${work}/settings`,
    p: multi ? `/account/${oid}` : "/account",
    o: multi ? `/organization/${oid}/settings` : "/organization/settings",
  };
};
const resolve = (to, tenancy, organizations) => {
  const { pathname, search } = new URL(to, "http://localhost");
  return resolveSettings(pathname, search, tenancy, organizations);
};
const assertReplace = (from, to, tenancy, organizations) => {
  assert.equal(resolve(from, tenancy, organizations)?.redirect, to, from);
  assert.equal(resolve(to, tenancy, organizations)?.redirect, null, to);
};

test("canonical P/W/O routes and legacy aliases resolve in both tenancy modes", () => {
  for (const mode of modes) {
    const { work, w, p, o } = paths(mode);
    const orgs = fixture("owner", "admin");
    for (const [root, pages] of [
      [p, ["credentials", "for-agents", "connectors"]],
      [
        w,
        [
          "general",
          "members",
          "dispatch-groups",
          "agent-context",
          "automation",
          "connectors",
          "projects",
          "webhooks",
          "limits",
        ],
      ],
      [
        o,
        [
          "general",
          "members",
          "machines",
          "agent-context",
          "connectors",
          "webhooks",
          "limits",
        ],
      ],
    ])
      for (const page of pages) {
        const url = `${root}/${page}`;
        assert.equal(safeReturn(url), url);
        assert.equal(resolve(url, mode, orgs)?.target.page, page);
        assert.equal(resolve(url, mode, orgs)?.redirect, null);
      }
    assert.equal(resolve("/account?oauth=error", mode, orgs)?.redirect, null);
    assert.equal(resolve(`/organization/${oid}`, mode, orgs), null);
    for (const [from, target] of [
      [w, `${w}/general`],
      [o, `${o}/general`],
      [`${o}/workspaces`, `${o}/general`],
      [`${w}/account`, "/account"],
      [`${w}/credentials`, `${p}/credentials`],
      [`${work}/for-agents?tab=memory`, `${p}/for-agents?tab=memory`],
      [`${work}/for-agents?tab=garbage`, `${p}/for-agents`],
      [`${w}/org-agent-context?tab=skills`, `${o}/agent-context?tab=skills`],
      [`${w}/organization`, `${o}/general`],
      [
        `${w}/machines?connection=${mid}&setup=local&return=agents&view=org`,
        `${o}/machines?machine=${mid}&workspace=${wid}&setup=local&return=agents`,
      ],
      [
        `${w}/agents?tab=groups&machine=${mid}&add=1`,
        `${w}/dispatch-groups?machine=${mid}`,
      ],
      [`${w}/connectors?scope=personal`, `${p}/connectors`],
      [`${w}/connectors?scope=organization`, `${o}/connectors`],
      [`${w}/connectors?scope=other`, `${w}/connectors`],
      [`${w}/webhooks?scope=organization`, `${o}/webhooks`],
      [`${w}/webhooks?scope=workspace`, `${w}/webhooks`],
      [
        `${w}/automation?show=triggers&scope=workspace`,
        `${w}/automation?show=triggers`,
      ],
    ]) {
      assert.equal(safeReturn(from), from);
      assertReplace(from, target, mode, orgs);
    }
  }
});

test("known but denied pages redirect before mounting; lost tenancy never forwards parameters", () => {
  for (const mode of modes) {
    const { w, p, o } = paths(mode);
    for (const [role, wsRole, firstW, firstO] of [
      ["admin", "admin", "general", "general"],
      ["member", "member", "agent-context", "machines"],
      ["member", "viewer", "connectors", "machines"],
      ["viewer", "viewer", "connectors", "connectors"],
    ]) {
      const orgs = fixture(role, wsRole, "archived");
      assertReplace(w, `${w}/${firstW}`, mode, orgs);
      assertReplace(o, `${o}/${firstO}`, mode, orgs);
      assert.equal(resolve(`${p}/for-agents`, mode, orgs)?.redirect, null);
      if (role !== "admin") {
        assertReplace(
          `${w}/dispatch-groups?machine=${mid}`,
          `${w}/${firstW}`,
          mode,
          orgs,
        );
        assertReplace(`${o}/webhooks`, `${o}/${firstO}`, mode, orgs);
      }
    }
    assert.equal(
      resolve(
        `${w}/agents?machine=${mid}`,
        mode,
        fixture("owner", "admin", "deleted"),
      ),
      null,
    );
    assert.equal(resolve(o, mode, []), null);
    assert.equal(resolve("/account", mode, [])?.redirect, null);
    assert.equal(resolve("/account/credentials", mode, [])?.redirect, null);
  }
  assertReplace(
    "/account/credentials",
    `/account/${oid}/credentials`,
    modes[1],
    [{ ...fixture("viewer", "viewer")[0], workspaces: [] }],
  );
  assert.equal(
    resolve(
      `/account/${other}/connectors`,
      modes[1],
      fixture("owner", "admin"),
    ),
    null,
  );
});

test("Workspace Agents canonicalizes legacy paths before mounting and preserves only local resource parameters", () => {
  for (const mode of modes) {
    const { work, w } = paths(mode);
    const redirect = (url, orgs) => {
      const location = new URL(url, "http://localhost");
      const scope = resolveWorkspace(location.pathname, mode, orgs);
      return scope && agentsRedirect(location, mode, scope);
    };
    const owner = fixture("owner", "admin");
    const member = fixture("member", "member");
    const viewer = fixture("viewer", "viewer");
    assert.equal(
      redirect(`${w}/agents?connection=${mid}&add=1#local`, owner),
      `${work}/agents?machine=${mid}&add=1#local`,
    );
    assert.equal(
      redirect(
        `${w}/agents?machine=${mid}&connection=${other}&scope=workspace#source`,
        member,
      ),
      `${work}/agents?machine=${mid}#source`,
    );
    assert.equal(
      redirect(
        `${work}/agents?machine=invalid&connection=${mid}&add=invalid#source`,
        owner,
      ),
      `${work}/agents#source`,
    );
    assert.equal(redirect(`${work}/agents?machine=${mid}`, owner), null);
    assert.equal(
      redirect(`${w}/agents?tab=groups&machine=${mid}`, owner),
      null,
    );
    assertReplace(
      `${w}/agents?tab=groups&machine=${mid}`,
      `${w}/agent-context`,
      mode,
      member,
    );
    assert.equal(
      redirect(`${w}/agents?machine=${mid}`, viewer),
      `${work}/boards`,
    );
    assert.equal(redirect(`${work}/agents?add=1`, viewer), `${work}/boards`);
    assert.equal(redirect(`${work}/agents`, fixture("admin", "viewer")), null);
    assert.equal(redirect(`${work}/agents?machine=${mid}`, []), null);
    assert.equal(agentsQuery(`?machine=${mid}&add=1`, { switching: true }), "");
    const [org] = owner;
    assert.equal(
      workspaceReturn(
        `${work}/agents?machine=${mid}&add=1#source`,
        mode,
        org,
        org.workspaces[0],
      ),
      `${work}/agents?machine=${mid}#source`,
    );
    const [viewerOrg] = viewer;
    assert.equal(
      workspaceReturn(
        `${work}/agents?machine=${mid}#source`,
        mode,
        viewerOrg,
        viewerOrg.workspaces[0],
      ),
      null,
    );
  }
});

test("login return is exact and Back restores only work in the active Workspace", () => {
  for (const mode of modes) {
    const { work, w } = paths(mode);
    const [org] = fixture("owner", "admin");
    const [ws] = org.workspaces;
    const back = `${work}/channels/${mid}?at=8#message`;
    assert.equal(safeReturn(back), back);
    assert.equal(workspaceReturn(back, mode, org, ws), back);
    assert.equal(
      workspaceReturn(back, mode, org, { ...ws, lifecycle: "archived" }),
      null,
    );
    for (const url of [
      "/inbox",
      "/account",
      `${w}/agents`,
      `${work}/for-agents`,
    ]) {
      assert.equal(safeReturn(url), url);
      assert.equal(workspaceReturn(url, mode, org, ws), null);
    }
    for (const bad of [
      "overview",
      "fleet",
      "settings/cloud",
      "settings/connections",
      "settings/my-machines",
      "settings/agents/extra",
      "channels//",
      "boards/wrong-id",
    ]) {
      assert.equal(safeReturn(`${work}/${bad}`), null);
    }
    assert.equal(safeReturn(`/app${back}`), null);
  }
  for (const bad of [
    "//example.com/account",
    "https://x.test/account",
    "/\\account",
    "/ABC/settings",
    "/account/wrong-id/credentials",
    `/invite/${"a".repeat(64)}`,
    "/oauth/consent",
    "/billing/orgs/1",
    "/admin",
    "/account?q=\u0000",
  ])
    assert.equal(safeReturn(bad), null);
  assert.equal(
    settingsQuery(`?tab=skills&machine=${mid}`, "agent-context", true),
    "?tab=skills",
  );
});

test("rendered rail under /app has only the current scope's authorized pages and correct hrefs", async (t) => {
  for (const [key, value] of Object.entries({
    document: { baseURI: "http://localhost/app/" },
    location: { origin: "http://localhost" },
    window: { addEventListener() {} },
    BroadcastChannel: undefined,
  })) {
    const original = Object.getOwnPropertyDescriptor(globalThis, key);
    Object.defineProperty(globalThis, key, { configurable: true, value });
    t.after(() =>
      original
        ? Object.defineProperty(globalThis, key, original)
        : delete globalThis[key],
    );
  }
  const vite = await createServer({
    configFile: false,
    appType: "custom",
    server: { middlewareMode: true, ws: false },
  });
  t.after(() => vite.close());
  const { SettingsNav } = await vite.ssrLoadModule(
    "/src/shell/SettingsNav.tsx",
  );
  const { w, o, p } = paths(modes[1]);
  const orgs = fixture("member", "viewer");
  const render = (url) =>
    renderToStaticMarkup(
      createElement(
        MemoryRouter,
        { basename: "/app", initialEntries: [`/app${url}`] },
        createElement(SettingsNav, {
          target: resolve(url, modes[1], orgs).target,
          tenancy: modes[1],
          close() {},
        }),
      ),
    );
  const hrefs = (html) =>
    Array.from(html.matchAll(/href="([^"]+)"/g), ([, href]) => href);
  assert.deepEqual(hrefs(render(`${w}/connectors`)), [
    `/app${w}/connectors`,
    `/app${w}/projects`,
  ]);
  assert.deepEqual(hrefs(render(`${o}/machines`)), [
    `/app${o}/machines`,
    `/app${o}/connectors`,
  ]);
  assert.deepEqual(hrefs(render(`${p}/for-agents`)), [
    "/app/account",
    `/app${p}/credentials`,
    `/app${p}/for-agents`,
    `/app${p}/connectors`,
  ]);

  const { SettingsShell } = await vite.ssrLoadModule(
    "/src/shell/SettingsShell.tsx",
  );
  const { WorkspaceHeading } = await vite.ssrLoadModule(
    "/src/pages/Workspace.tsx",
  );
  const renderShell = (url, tenancy, organizations, state) => {
    const router = createMemoryRouter(
      [
        {
          path: "*",
          element: createElement(SettingsShell, {
            target: resolve(url, tenancy, organizations).target,
            tenancy,
            session: {
              account_id: "alex",
              display_name: "Alex Morgan",
              email: "alex@example.test",
              organizations,
            },
            capabilities: { surfaces: [] },
            recent: null,
            children: () =>
              createElement(WorkspaceHeading, {
                title: "Detail title",
                detail: "Page subtitle",
              }),
          }),
        },
      ],
      { basename: "/app", initialEntries: [{ pathname: `/app${url}`, state }] },
    );
    try {
      return renderToStaticMarkup(createElement(RouterProvider, { router }));
    } finally {
      router.dispose();
    }
  };
  const [first] = fixture("owner", "admin");
  first.name = "Demo Studio";
  first.workspaces[0].name = "Studio";
  const second = {
    ...first,
    organization_id: other,
    name: "Field Office",
    workspaces: [{ ...first.workspaces[0], workspace_id: mid }],
  };
  for (const tenancy of modes) {
    const multi = tenancy === "multi_organization";
    const orgs = multi ? [first, second] : [first];
    const { work, w, o, p } = paths(tenancy);
    for (const [url, scope] of [
      [`${w}/general`, "Workspace"],
      [`${o}/general`, "Organization"],
      ["/account", "Personal"],
      [`${p}/credentials`, "Personal"],
      [`${p}/for-agents`, "Personal"],
      [`${p}/connectors`, "Personal"],
    ]) {
      const html = renderShell(url, tenancy, orgs, {
        account: "alex",
        returnTo: `${work}/boards?view=review#card`,
      });
      const rail = html.match(
        /<aside[^>]*class="sidebar ui-sidebar"[\s\S]*?<\/aside>/,
      )[0];
      const main = html.match(/<main[\s\S]*?<\/main>/)[0];
      assert.match(
        rail,
        new RegExp(`<nav aria-label="${scope} settings"`),
        url,
      );
      assert.match(
        rail,
        /<footer[\s\S]*Alex Morgan[\s\S]*aria-label="Account and theme"/,
      );
      assert.match(
        rail,
        /aria-label="Search" aria-haspopup="dialog"[^>]*>[\s\S]*?<\/button><span[^>]*class="tooltip"[^>]*>Open command palette<\/span>/,
      );
      assert.match(rail, /aria-label="Back to Studio"/);
      assert.doesNotMatch(rail, /\stitle=/);
      assert.ok(hrefs(rail).includes(`/app${work}/boards?view=review#card`));
      assert.match(html, /href="#workspace-content"[^>]*>Skip to content/);
      assert.match(main, /id="workspace-content" tabindex="-1"/);
      const header = html.match(
        /<header[^>]*class="topbar ui-topbar"[^>]*>[\s\S]*?<\/header>/,
      )[0];
      assert.equal((html.match(/<h1[ >]/g) ?? []).length, 1);
      assert.match(header, /<h1[^>]*>.+<\/h1>/);
      assert.doesNotMatch(main, /Detail title/);
      assert.match(main, /<p class="lead">Page subtitle<\/p>/);
      assert.doesNotMatch(main, /Demo Studio|settings-back|settings-identity/);
      assert.equal(
        (rail.match(/aria-haspopup="listbox"/g) ?? []).length,
        Number(scope === "Workspace") + Number(multi),
        url,
      );
      if (multi || scope === "Organization") assert.match(rail, /Demo Studio/);
      else assert.doesNotMatch(rail, /Demo Studio|Field Office/);
    }
    for (const [organizations, path, label] of [
      [[], "/workspaces", "Back to workspaces"],
      [
        [{ ...first, workspaces: [] }],
        multi ? `/organization/${oid}` : "/workspaces",
        multi ? "Back to Demo Studio" : "Back to workspaces",
      ],
    ]) {
      const html = renderShell("/account", tenancy, organizations);
      assert.equal(
        (html.match(/aria-haspopup="listbox"/g) ?? []).length,
        Number(multi && organizations.length > 0),
      );
      assert.ok(hrefs(html).includes(`/app${path}`));
      assert.ok(html.includes(`aria-label="${label}"`));
    }
  }
  const duplicate = renderShell(
    `/${other}/${mid}/settings/general`,
    modes[1],
    [first, second],
    {
      account: "alex",
      returnTo: `/${oid}/${wid}/boards#wrong`,
    },
  );
  assert.match(duplicate, /Field Office/);
  assert.ok(hrefs(duplicate).includes(`/app/${other}/${mid}/boards`));
  assert.doesNotMatch(duplicate, /#wrong/);
});

test("Profile carries the selected Organization across settings scopes and ignores a stale recent Workspace", () => {
  const tenancy = "multi_organization";
  const [orgA] = fixture("owner", "admin");
  const orgB = {
    ...orgA,
    organization_id: other,
    workspaces: [
      { ...orgA.workspaces[0], workspace_id: mid, is_default: true },
    ],
  };
  const orgs = [orgA, orgB];
  const account = "alex";
  const oldReturn = `/${oid}/${wid}/boards?view=old#card`;
  const oldState = { account, returnTo: oldReturn };
  const initialProfile = resolveSettings(
    "/account",
    "",
    tenancy,
    orgs,
    null,
    settingsEntry(tenancy, orgs, account, oldState).org,
  ).target;
  assert.equal(initialProfile.org, orgA);
  const orgBState = { account, organizationId: other };
  for (const scopedPath of [
    `/organization/${other}/settings/general`,
    `/account/${other}/credentials`,
  ]) {
    const selected = resolveSettings(
      scopedPath,
      "",
      tenancy,
      orgs,
      wid,
      orgA,
    ).target;
    const shell = settingsWorkspace(selected, tenancy, wid, account, oldState);
    assert.equal(shell.state.organizationId, other);
    assert.equal(shell.returnTo, undefined);
    assert.equal(shell.workspace, orgB.workspaces[0]);
    for (const state of [
      orgBState,
      shell.state,
      { ...orgBState, returnTo: oldReturn },
    ]) {
      const fromState = settingsEntry(tenancy, orgs, account, state);
      const profile = resolveSettings(
        "/account",
        "",
        tenancy,
        orgs,
        wid,
        fromState.org,
      ).target;
      assert.equal(profile.org, orgB);
      assert.equal(fromState.entry, undefined);
    }
  }
  assert.deepEqual(
    settingsEntry(tenancy, orgs, "another-account", orgBState),
    {},
  );
  assert.equal(
    settingsEntry(tenancy, [orgA], account, orgBState).org,
    undefined,
  );
});

test("an explicit active Workspace entry beats the fallback even when recent storage is unavailable", () => {
  const tenancy = "multi_organization";
  const [org] = fixture("owner", "admin");
  org.workspaces[0].is_default = true;
  org.workspaces.push({
    ...org.workspaces[0],
    workspace_id: mid,
    is_default: false,
  });
  const state = {
    account: "alex",
    returnTo: `/${oid}/${mid}/boards?view=review#card`,
  };
  const profile = resolveSettings("/account", "", tenancy, [org]).target;
  for (const recent of [null, wid]) {
    const chosen = settingsWorkspace(profile, tenancy, recent, "alex", state);
    assert.equal(chosen.workspace.workspace_id, mid);
    assert.equal(chosen.returnTo, state.returnTo);
  }
  org.workspaces[1].lifecycle = "archived";
  assert.equal(
    settingsWorkspace(profile, tenancy, null, "alex", state).workspace
      .workspace_id,
    wid,
  );
});

test("a scheduling draft guards its machine filter without trapping unrelated query changes", () => {
  const currentLocation = {
    pathname: `/${wid}/agents`,
    search: `?machine=${wid}`,
  };
  const attempt = (search, pathname = currentLocation.pathname) => ({
    currentLocation,
    nextLocation: { pathname, search },
  });
  assert.equal(
    blockAgentContextNavigation(attempt(`?machine=${mid}`), false, false, [
      "machine",
    ]),
    true,
  );
  assert.equal(
    blockAgentContextNavigation(attempt(""), false, false, ["machine"]),
    true,
  );
  assert.equal(
    blockAgentContextNavigation(
      attempt(`?machine=${wid}&add=1`),
      false,
      false,
      ["machine"],
    ),
    false,
  );
  assert.equal(
    blockAgentContextNavigation(attempt(`?machine=${wid}&add=1`), true, false, [
      "machine",
    ]),
    true,
  );
  assert.equal(
    blockAgentContextNavigation(attempt("", "/account"), false, false, [
      undefined,
    ]),
    true,
  );
});
