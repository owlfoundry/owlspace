import assert from "node:assert/strict";
import { test } from "node:test";
import { safeReturn, surfaceOpenId } from "../src/routes.ts";
import {
  accountSurfaces,
  authorizedManagementPath,
  surfaceContextAction,
  organizationManagementSurface,
  organizationNavSurfaces,
  organizationSidebarSurfaces,
  organizationSurfaces,
  paletteSurfaces,
  resolveSurfaceOpen,
  surfaceLinks,
} from "../src/shell/extension-surfaces.ts";

const origin = "https://owlspace.test";
const orgA = { organization_id: "org-a", workspaces: [] };
const orgB = { organization_id: "org-b", workspaces: [] };
const surface = (
  surface_id,
  scope,
  href,
  scope_id = null,
  slot = "navigation",
) => ({ surface_id, scope, href, scope_id, slot, label: surface_id });

test("only a literal single-segment open route can be remembered for sign in", () => {
  assert.equal(surfaceOpenId("/open/example-42"), "example-42");
  assert.equal(safeReturn("/open/example-42"), "/open/example-42");
  for (const path of [
    "/open",
    "/open/",
    "/open/a/",
    "/open/a/b",
    "/open/A",
    "/open/a_",
    "/open/é",
    "/open/a%2fb",
    "/open/%61",
    "/open/a\\b",
    "/open/a?",
    "/open/a#",
    "/open/a\n",
    "/open//external.test",
    "//external.test/open/a",
    "/app/open/a",
  ]) {
    assert.equal(surfaceOpenId(path), null, path);
    assert.equal(safeReturn(path), null, path);
  }
});

test("surface placement preserves distinct account actions, scopes and slots", () => {
  const links = surfaceLinks(
    [
      surface("first", "account", "/first"),
      surface("second", "account", "/second"),
      surface("extension", "organization", "/org-a", "org-a"),
      surface("extension", "organization", "/org-a", "org-a"),
      surface("extension", "organization", "/org-a", "org-a", "sidebar"),
      surface("extension", "organization", "/org-b", "org-b"),
      surface("legacy", "organization", "/legacy"),
      surface("foreign", "account", "//foreign.test/"),
    ],
    origin,
  );
  assert.deepEqual(
    accountSurfaces(links).map(({ surface_id }) => surface_id),
    ["first", "second"],
  );
  assert.deepEqual(
    organizationSurfaces(links, orgA).map(({ slot }) => slot),
    ["navigation", "sidebar"],
  );
  assert.deepEqual(
    organizationSidebarSurfaces(links, orgA).map(({ surface_id, href }) => [
      surface_id,
      href,
    ]),
    [["extension", `${origin}/org-a`]],
  );
  assert.deepEqual(
    organizationNavSurfaces(links, orgA).map(({ surface_id, href }) => [
      surface_id,
      href,
    ]),
    [["extension", `${origin}/org-a`]],
  );
  assert.deepEqual(
    organizationSidebarSurfaces(
      surfaceLinks(
        [
          surface(
            "billing",
            "organization",
            "/billing/org-a",
            "org-a",
            "navigation",
          ),
          surface(
            "upgrade",
            "organization",
            "/upgrade/org-a",
            "org-a",
            "sidebar",
          ),
          surface("hidden", "organization", "/hidden/org-a", "org-a", "footer"),
        ],
        origin,
      ),
      orgA,
    ).map(({ surface_id }) => surface_id),
    ["billing", "upgrade"],
  );
  assert.deepEqual(
    organizationSurfaces(links, orgB).map(({ href }) => href),
    [`${origin}/org-b`],
  );
  assert.deepEqual(organizationSurfaces(links, undefined), []);
  assert.deepEqual(
    paletteSurfaces(links, orgA, undefined).map(({ href }) => href),
    [
      `${origin}/first`,
      `${origin}/second`,
      `${origin}/org-a`,
      `${origin}/legacy`,
    ],
  );
});

test("open uses only a unique authorized destination and never picks another organization", () => {
  const resolve = (surfaces, organizations = [orgA, orgB]) =>
    resolveSurfaceOpen("example", surfaces, organizations, "/app/", origin);
  const a = surface("example", "organization", "/extensions/a", "org-a");
  const b = surface("example", "organization", "/extensions/b", "org-b");
  assert.equal(resolve([a, b]), null);
  assert.equal(resolve([b, a], [orgA]), `${origin}/extensions/a`);
  assert.equal(resolve([a], [orgB]), null);
  assert.equal(
    resolve([a, { ...a, slot: "sidebar" }]),
    `${origin}/extensions/a`,
  );
  assert.equal(resolve([a, { ...a, href: "/different" }]), null);
  assert.equal(resolve([surface("example", "organization", "/legacy")]), null);
  assert.equal(
    resolve([surface("example", "account", "/account-extension")], []),
    `${origin}/account-extension`,
  );
  for (const href of [
    "//other-origin.test/",
    "https://other-origin.test/",
    "/\\other-origin.test/",
    "/app/open",
    "/app/open/next",
    "/app/OPEN/next?foo#bar",
    "/app/foo/../open/next",
    "/app/%6fpen/next",
    "/app//open/next",
  ]) {
    assert.equal(resolve([surface("example", "account", href)]), null, href);
  }
});

test("management surfaces match the authorized Organization and exact destination", () => {
  const target = "/example/org-a";
  const href = `${origin}${target}`;
  const links = surfaceLinks(
    [
      { ...surface("account", "account", target), badge_tone: "accent" },
      {
        ...surface("other", "organization", target, "org-b"),
        badge_tone: "accent",
      },
      {
        ...surface("unrelated", "organization", `${target}?view=more`, "org-a"),
        badge_tone: "accent",
      },
      surface(
        "foreign",
        "organization",
        "//foreign.test/example/org-a",
        "org-a",
      ),
    ],
    origin,
  );
  assert.equal(organizationManagementSurface(links, orgA, href), undefined);
  const plain = surface(
    "management",
    "organization",
    target,
    "org-a",
    "sidebar",
  );
  const match = {
    ...surface("management", "organization", target, "org-a"),
    badge: "Explore options",
    badge_tone: "accent",
  };
  assert.equal(
    organizationManagementSurface(
      [...links, ...surfaceLinks([plain, match], origin)],
      orgA,
      href,
    )?.badge,
    "Explore options",
  );
  assert.equal(
    paletteSurfaces(
      [...links, ...surfaceLinks([plain, match], origin)],
      orgA,
      undefined,
    ).filter((link) => link.href === href).length,
    1,
  );
});

test("context actions belong to one authorized Organization and never add navigation targets", () => {
  const orgSurface = {
    ...surface("limits", "organization", "/manage/org-a", "org-a"),
    context_actions: [
      { context: "seats", label: "Invalid", href: "//foreign.test/" },
      { context: "storage", label: "Files", href: "/manage/org-a/files" },
      { context: "seats", label: "  Seats  ", href: "/manage/org-a?tab=seats" },
    ],
  };
  const surfaces = [
    orgSurface,
    { ...orgSurface, scope: "workspace", scope_id: "org-b" },
  ];
  assert.deepEqual(surfaceContextAction(surfaces, "org-a", "seats", origin), {
    href: `${origin}/manage/org-a?tab=seats`,
    label: "Seats",
  });
  for (const [id, context] of [
    ["org-b", "seats"],
    ["org-a", "pages_count"],
  ])
    assert.equal(
      surfaceContextAction(surfaces, id, context, origin),
      undefined,
    );
  assert.equal(surfaceContextAction([], "org-a", "seats", origin), undefined);
  const links = surfaceLinks([orgSurface], origin);
  assert.deepEqual(
    organizationSidebarSurfaces(links, orgA).map(({ href }) => href),
    [`${origin}/manage/org-a`],
  );
  assert.deepEqual(
    paletteSurfaces(links, orgA, undefined).map(({ href }) => href),
    [`${origin}/manage/org-a`],
  );
});

test("quota management URLs require the caller's Organization and a literal route boundary", () => {
  const surfaces = [
    surface("limits", "organization", "/manage/org-a/", "org-a"),
  ];
  for (const path of [
    "/manage/org-a?tab=pages",
    "/manage/org-a/files?tab=usage",
  ]) {
    assert.equal(
      authorizedManagementPath(surfaces, "org-a", path, origin),
      `${origin}${path}`,
    );
    assert.equal(
      authorizedManagementPath(surfaces, "org-b", path, origin),
      undefined,
    );
    assert.equal(
      authorizedManagementPath([], "org-a", path, origin),
      undefined,
    );
  }
  for (const path of [
    "/manage/org-ab",
    "/manage/org-b",
    "/manage/org-a/../org-b",
    "/manage/org-a/%2f..%2forg-b",
    "//outside.test/manage/org-a",
  ]) {
    assert.equal(
      authorizedManagementPath(surfaces, "org-a", path, origin),
      undefined,
    );
  }
});
