import assert from "node:assert/strict";
import { test } from "node:test";
import { URL } from "node:url";
import { QueryClient } from "@tanstack/react-query";
import { act, createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { createMemoryRouter, MemoryRouter, RouterProvider } from "react-router";
import {
  buildPromoteBody,
  memberDiffersFromOrgDefault,
  parseMemberQuotaDraft,
  parseQuotaDraft,
  quotaBytesToDraft,
  resolveSpaceScope,
  spaceDriveCapabilities,
  spaceDriveQueryKey,
  spaceDriveTarget,
  visibleSpaceScopes,
  writablePromoteTargets,
} from "../src/api/space-files-model.ts";
import {
  clearRuntimeAuthorityCache,
  queryAuthorityScope,
} from "../src/api/runtime-authority.ts";
import {
  workspaceEventQuery,
  workspaceVisibilityRefresh,
} from "../src/api/realtime-policy.ts";
import { startWorkspaceSocket } from "../src/api/workspace-socket.ts";
import { workspaceKey } from "../src/api/workspace-cache.ts";
import { translator } from "../src/i18n/translate.ts";
import { lifecycleHarness } from "./lifecycle-harness.mjs";

const orgId = "00000000-0000-4000-8000-000000000010";
const wsActiveId = "00000000-0000-4000-8000-000000000020";
const wsSecondId = "00000000-0000-4000-8000-000000000021";
const wsArchivedId = "00000000-0000-4000-8000-000000000022";
const accountId = "00000000-0000-4000-8000-000000000030";
const pathId = "00000000-0000-4000-8000-000000000040";
const versionId = "00000000-0000-4000-8000-000000000050";
const versionId2 = "00000000-0000-4000-8000-000000000051";

function createTestDom() {
  const noop = () => {};
  class Node {
    constructor(nodeType, nodeName) {
      this.nodeType = nodeType;
      this.nodeName = nodeName;
      this.tagName = nodeName;
      this.childNodes = [];
      this.parentNode = null;
      this.ownerDocument = document;
      this.attributes = new Map();
      this.dataset = {};
      this.style = {};
      this.disabled = false;
      this.value = "";
      this.open = false;
      this.isConnected = false;
    }
    get firstChild() {
      return this.childNodes[0] ?? null;
    }
    get textContent() {
      return this.nodeType === 3
        ? (this.nodeValue ?? "")
        : this.childNodes.map((child) => child.textContent).join("");
    }
    set textContent(value) {
      this.childNodes = [];
      if (value) this.appendChild(document.createTextNode(String(value)));
    }
    appendChild(child) {
      if (child.parentNode) child.parentNode.removeChild(child);
      child.parentNode = this;
      this.childNodes.push(child);
      return child;
    }
    insertBefore(child, before) {
      if (!before) return this.appendChild(child);
      if (child.parentNode) child.parentNode.removeChild(child);
      const idx = this.childNodes.indexOf(before);
      child.parentNode = this;
      if (idx === -1) this.childNodes.push(child);
      else this.childNodes.splice(idx, 0, child);
      return child;
    }
    removeChild(child) {
      const idx = this.childNodes.indexOf(child);
      if (idx >= 0) this.childNodes.splice(idx, 1);
      child.parentNode = null;
      return child;
    }
    setAttribute(name, value) {
      const str = String(value);
      this.attributes.set(name, str);
      if (name === "disabled") this.disabled = true;
      if (name === "open") this.open = true;
      if (name.startsWith("data-")) {
        const key = name
          .slice(5)
          .replace(/-([a-z])/g, (_, ch) => ch.toUpperCase());
        this.dataset[key] = str;
      }
    }
    removeAttribute(name) {
      this.attributes.delete(name);
      if (name === "disabled") this.disabled = false;
      if (name === "open") this.open = false;
    }
    getAttribute(name) {
      return this.attributes.get(name) ?? null;
    }
    hasAttribute(name) {
      return this.attributes.has(name);
    }
    addEventListener() {}
    removeEventListener() {}
    contains(other) {
      let cursor = other;
      while (cursor) {
        if (cursor === this) return true;
        cursor = cursor.parentNode;
      }
      return false;
    }
    focus() {}
    showModal() {
      this.open = true;
    }
    close() {
      this.open = false;
    }
    closest() {
      return null;
    }
    matches() {
      return false;
    }
  }
  const document = {
    nodeType: 9,
    baseURI: "https://owlspace.test/",
    activeElement: null,
    documentElement: null,
    addEventListener: noop,
    removeEventListener: noop,
    createElement(tag) {
      return new Node(1, tag.toUpperCase());
    },
    createElementNS(_ns, tag) {
      return new Node(1, tag.toUpperCase());
    },
    createTextNode(text) {
      const node = new Node(3, "#text");
      node.nodeValue = String(text);
      return node;
    },
    createComment(text) {
      const node = new Node(8, "#comment");
      node.nodeValue = String(text);
      return node;
    },
    getElementById: () => null,
  };
  document.documentElement = new Node(1, "HTML");
  const window = {
    document,
    HTMLIFrameElement: class {},
    HTMLElement: Node,
    addEventListener: noop,
    removeEventListener: noop,
  };
  document.defaultView = window;
  const container = new Node(1, "DIV");

  function findAll(root, predicate, acc = []) {
    if (predicate(root)) acc.push(root);
    for (const child of root.childNodes) findAll(child, predicate, acc);
    return acc;
  }
  function reactProps(node) {
    const key = Object.keys(node).find((name) =>
      name.startsWith("__reactProps$"),
    );
    return key ? node[key] : undefined;
  }
  return {
    document,
    window,
    container,
    HTMLElement: Node,
    findAll,
    reactProps,
  };
}

const flush = async () => {
  await act(async () => {
    await new Promise((resolve) => globalThis.setTimeout(resolve, 20));
  });
};

test("three-tier drive capabilities enforce viewer, member, admin, archived, and suspended rules", () => {
  const viewer = spaceDriveCapabilities(
    { role: "viewer", suspended: false },
    { effective_role: "viewer", lifecycle: "active" },
  );
  assert.deepEqual(viewer, {
    workspace: { visible: true, canWrite: false, canDelete: false },
    organization: { visible: true, canWrite: false, canDelete: false },
    personal: { visible: false, canWrite: false, canDelete: false },
  });
  assert.deepEqual(visibleSpaceScopes({ role: "viewer" }), [
    "workspace",
    "organization",
  ]);
  assert.equal(resolveSpaceScope("personal", { role: "viewer" }), "workspace");
  assert.equal(
    resolveSpaceScope("organization", { role: "viewer" }),
    "organization",
  );

  const member = spaceDriveCapabilities(
    { role: "member", suspended: false },
    { effective_role: "member", lifecycle: "active" },
  );
  assert.deepEqual(member, {
    workspace: { visible: true, canWrite: true, canDelete: true },
    organization: { visible: true, canWrite: false, canDelete: false },
    personal: { visible: true, canWrite: true, canDelete: true },
  });
  assert.deepEqual(visibleSpaceScopes({ role: "member" }), [
    "workspace",
    "organization",
    "personal",
  ]);
  assert.equal(resolveSpaceScope("personal", { role: "member" }), "personal");

  const adminSuspended = spaceDriveCapabilities(
    { role: "admin", suspended: true },
    { effective_role: "admin", lifecycle: "active" },
  );
  assert.deepEqual(adminSuspended, {
    workspace: { visible: true, canWrite: false, canDelete: true },
    organization: { visible: true, canWrite: false, canDelete: true },
    personal: { visible: true, canWrite: false, canDelete: true },
  });

  const adminArchivedWs = spaceDriveCapabilities(
    { role: "owner", suspended: false },
    { effective_role: "admin", lifecycle: "archived" },
  );
  assert.deepEqual(adminArchivedWs, {
    workspace: { visible: true, canWrite: false, canDelete: false },
    organization: { visible: true, canWrite: true, canDelete: true },
    personal: { visible: true, canWrite: true, canDelete: true },
  });
});

test("promote targets filter by role and strip target_workspace_id for non-workspace destinations", () => {
  const workspaces = [
    {
      workspace_id: wsActiveId,
      name: "Core",
      effective_role: "member",
      lifecycle: "active",
    },
    {
      workspace_id: wsSecondId,
      name: "Docs",
      effective_role: "viewer",
      lifecycle: "active",
    },
    {
      workspace_id: wsArchivedId,
      name: "Old",
      effective_role: "admin",
      lifecycle: "archived",
    },
  ];

  const viewerTargets = writablePromoteTargets(
    {
      organization_id: orgId,
      name: "Acme",
      role: "viewer",
      suspended: false,
      workspaces: [
        {
          workspace_id: wsSecondId,
          name: "Docs",
          effective_role: "viewer",
          lifecycle: "active",
        },
      ],
    },
    wsSecondId,
  );
  assert.deepEqual(viewerTargets.scopes, []);

  const memberTargets = writablePromoteTargets(
    {
      organization_id: orgId,
      name: "Acme",
      role: "member",
      suspended: false,
      workspaces,
    },
    wsActiveId,
  );
  assert.deepEqual(memberTargets.scopes, ["workspace", "personal"]);
  assert.deepEqual(
    memberTargets.workspaces.map((entry) => entry.workspace_id),
    [wsActiveId],
  );
  assert.equal(memberTargets.defaultWorkspaceId, wsActiveId);

  const adminTargets = writablePromoteTargets(
    {
      organization_id: orgId,
      name: "Acme",
      role: "admin",
      suspended: false,
      workspaces,
    },
    wsSecondId,
  );
  assert.deepEqual(adminTargets.scopes, [
    "workspace",
    "organization",
    "personal",
  ]);
  assert.equal(adminTargets.defaultWorkspaceId, wsActiveId);

  const suspendedTargets = writablePromoteTargets(
    {
      organization_id: orgId,
      name: "Acme",
      role: "owner",
      suspended: true,
      workspaces,
    },
    wsActiveId,
  );
  assert.deepEqual(suspendedTargets.scopes, []);

  assert.deepEqual(
    buildPromoteBody({
      path: "shared/report.pdf",
      expected_revision: 0,
      operation_id: "op-1",
      target_scope: "organization",
      target_workspace_id: wsActiveId,
    }),
    {
      path: "shared/report.pdf",
      expected_revision: 0,
      operation_id: "op-1",
      target_scope: "organization",
      target_workspace_id: null,
    },
  );
  assert.deepEqual(
    buildPromoteBody({
      path: "notes/spec.md",
      expected_revision: 2,
      operation_id: "op-2",
      target_scope: "workspace",
      target_workspace_id: wsActiveId,
    }),
    {
      path: "notes/spec.md",
      expected_revision: 2,
      operation_id: "op-2",
      target_scope: "workspace",
      target_workspace_id: wsActiveId,
    },
  );
});

test("personal quota parsing enforces non-negative integers, prevents overflow, and round-trips non-KiB bytes losslessly", () => {
  assert.deepEqual(quotaBytesToDraft(null), { amount: "", unit: "MiB" });
  assert.deepEqual(quotaBytesToDraft(0), { amount: "0", unit: "MiB" });
  assert.deepEqual(quotaBytesToDraft(512 * 1024), {
    amount: "512",
    unit: "KiB",
  });
  assert.deepEqual(quotaBytesToDraft(250 * 1024 ** 2), {
    amount: "250",
    unit: "MiB",
  });
  assert.deepEqual(quotaBytesToDraft(2 * 1024 ** 3), {
    amount: "2",
    unit: "GiB",
  });

  // Non-1024-aligned values (e.g. 1 GiB + 1 B or 1500 B) round-trip losslessly via B unit.
  const unaligned = 1024 ** 3 + 1;
  const unalignedDraft = quotaBytesToDraft(unaligned);
  assert.deepEqual(unalignedDraft, { amount: String(unaligned), unit: "B" });
  assert.deepEqual(
    parseQuotaDraft(unalignedDraft.amount, unalignedDraft.unit),
    {
      ok: true,
      bytes: unaligned,
    },
  );

  assert.deepEqual(parseQuotaDraft("", "MiB"), { ok: true, bytes: null });
  assert.deepEqual(parseQuotaDraft("  ", "GiB"), { ok: true, bytes: null });
  assert.deepEqual(parseQuotaDraft("0", "GiB"), { ok: true, bytes: 0 });
  assert.deepEqual(parseQuotaDraft("500", "MiB"), {
    ok: true,
    bytes: 500 * 1024 ** 2,
  });

  // Decimals (including tiny values like 0.0001 that would round to 0), negatives, and overflow are rejected.
  for (const [amount, unit] of [
    ["0.0001", "KiB"],
    ["1.5", "GiB"],
    ["-1", "MiB"],
    ["abc", "MiB"],
    ["1e6", "B"],
    ["9007199254740992", "B"],
    ["9999999999", "GiB"],
  ]) {
    assert.deepEqual(
      parseQuotaDraft(amount, unit),
      { ok: false },
      `${amount} ${unit}`,
    );
  }

  // Member override parsing rejects blank input so Save never silently clears an equal-valued override.
  assert.deepEqual(parseMemberQuotaDraft("", "MiB"), { ok: false });
  assert.deepEqual(parseMemberQuotaDraft("   ", "GiB"), { ok: false });
  assert.deepEqual(parseMemberQuotaDraft("0", "MiB"), { ok: true, bytes: 0 });
  assert.deepEqual(parseMemberQuotaDraft("256", "MiB"), {
    ok: true,
    bytes: 256 * 1024 ** 2,
  });

  assert.equal(memberDiffersFromOrgDefault(null, null), false);
  assert.equal(memberDiffersFromOrgDefault(0, null), true);
  assert.equal(memberDiffersFromOrgDefault(1024, 1024), false);
  assert.equal(memberDiffersFromOrgDefault(2048, 1024), true);
});

test("workspace WS hints do not invalidate org/personal files or org usage, while org authority changes evict them", () => {
  const client = new QueryClient();
  const scope = { org: orgId, workspace: wsActiveId };
  const wsFilesKey = workspaceKey(scope, "files", "space");
  const orgKey = spaceDriveQueryKey({ scope: "organization", org: orgId });
  const personalKey = spaceDriveQueryKey({ scope: "personal", org: orgId });
  const personalUsageKey = ["personal-file-usage", orgId];
  const orgUsageKey = ["organization-usage", orgId];

  // Normal workspace WS hint affects Workspace Space Files only, never Org/Personal drives or Org usage.
  assert.equal(workspaceEventQuery(wsFilesKey, scope, "workspace"), true);
  for (const key of [orgKey, personalKey, personalUsageKey, orgUsageKey]) {
    assert.deepEqual(queryAuthorityScope(key), { org: orgId });
    assert.equal(workspaceEventQuery(key, scope, "workspace"), false);
    client.setQueryData(key, { sentinel: true });
  }

  // Real organization role/authority change still evicts all org/personal file and usage caches.
  clearRuntimeAuthorityCache(client, [{ org: orgId }]);
  for (const key of [orgKey, personalKey, personalUsageKey, orgUsageKey]) {
    assert.equal(client.getQueryData(key), undefined);
  }
});

test("promote and quota API helpers send exact OpenAPI routes and payloads", async (t) => {
  const calls = [];
  const { vite } = await lifecycleHarness(t, {
    fetch: async (input) => {
      const request =
        input instanceof globalThis.Request
          ? input
          : new globalThis.Request(input);
      const url = new URL(request.url);
      const bodyText =
        request.method === "GET" || request.method === "HEAD"
          ? undefined
          : await request.text();
      calls.push({
        method: request.method,
        path: url.pathname,
        search: url.search,
        csrf: request.headers.get("x-owlspace-csrf"),
        body: bodyText ? JSON.parse(bodyText) : undefined,
      });
      if (url.pathname === "/api/browser/auth/session") {
        return globalThis.Response.json({
          account_id: accountId,
          display_name: "Alice",
          csrf_token: "csrf-proof",
          organizations: [],
        });
      }
      if (url.pathname.endsWith("/promote")) {
        return globalThis.Response.json({
          path_id: pathId,
          version_id: versionId,
          size_bytes: 42,
          sha256: "abc",
          content_type: "text/plain",
        });
      }
      return new globalThis.Response(null, { status: 204 });
    },
  });

  const { revalidateSession } = await vite.ssrLoadModule("/src/api/session.ts");
  const {
    promoteSpaceFile,
    setDefaultPersonalFileQuota,
    setMemberPersonalFileQuota,
  } = await vite.ssrLoadModule("/src/api/files.ts");

  await revalidateSession();

  await promoteSpaceFile(
    spaceDriveTarget(orgId, wsActiveId, "personal"),
    pathId,
    versionId,
    buildPromoteBody({
      path: "team/plan.md",
      expected_revision: 0,
      operation_id: "op-promote-1",
      target_scope: "workspace",
      target_workspace_id: wsActiveId,
    }),
  );

  await setDefaultPersonalFileQuota(orgId, 500 * 1024 ** 2);
  await setMemberPersonalFileQuota(orgId, accountId, 0);
  await setMemberPersonalFileQuota(orgId, accountId, null);

  const mutations = calls.filter((entry) => entry.method !== "GET");
  assert.deepEqual(mutations, [
    {
      method: "POST",
      path: `/api/browser/organizations/${orgId}/space-files/${pathId}/versions/${versionId}/promote`,
      search: "?scope=personal",
      csrf: "csrf-proof",
      body: {
        path: "team/plan.md",
        expected_revision: 0,
        operation_id: "op-promote-1",
        target_scope: "workspace",
        target_workspace_id: wsActiveId,
      },
    },
    {
      method: "PUT",
      path: `/api/browser/organizations/${orgId}/file-quotas/default-personal`,
      search: "",
      csrf: "csrf-proof",
      body: { quota_bytes: 500 * 1024 ** 2 },
    },
    {
      method: "PUT",
      path: `/api/browser/organizations/${orgId}/members/${accountId}/personal-file-quota`,
      search: "",
      csrf: "csrf-proof",
      body: { quota_bytes: 0 },
    },
    {
      method: "PUT",
      path: `/api/browser/organizations/${orgId}/members/${accountId}/personal-file-quota`,
      search: "",
      csrf: "csrf-proof",
      body: { quota_bytes: null },
    },
  ]);
});

test("mounted Files page blocks viewer Personal requests, disables zero-quota Personal uploads, and closes Upload draft on drive switch / Back", async (t) => {
  const dom = createTestDom();
  const requests = [];
  let personalLimit = 0;

  const { vite } = await lifecycleHarness(t, {
    document: dom.document,
    window: dom.window,
    HTMLElement: dom.HTMLElement,
    fetch: async (input) => {
      const request =
        input instanceof globalThis.Request
          ? input
          : new globalThis.Request(input);
      const url = new URL(request.url);
      requests.push(`${request.method} ${url.pathname}${url.search}`);
      if (url.pathname.endsWith("/personal-usage")) {
        return globalThis.Response.json({
          used: 0,
          reserved: 0,
          limit: personalLimit,
          max_file_size_bytes: 1024 * 1024,
        });
      }
      if (url.pathname.includes(`/workspaces/${wsActiveId}/space-files`)) {
        return globalThis.Response.json({
          paths: [
            {
              path_id: "ws-path-1",
              canonical_path: "ws-sentinel.md",
              revision: 1,
              current_version_id: "ws-v1",
            },
          ],
          next_after: null,
        });
      }
      if (url.searchParams.get("scope") === "organization") {
        return globalThis.Response.json({
          paths: [
            {
              path_id: "org-path-1",
              canonical_path: "org-sentinel.md",
              revision: 1,
              current_version_id: "org-v1",
            },
          ],
          next_after: null,
        });
      }
      if (url.searchParams.get("scope") === "personal") {
        return globalThis.Response.json({
          paths: [
            {
              path_id: "personal-path-1",
              canonical_path: "personal-sentinel.md",
              revision: 1,
              current_version_id: "personal-v1",
            },
          ],
          next_after: null,
        });
      }
      return globalThis.Response.json({});
    },
  });

  const { createRoot } = await import("react-dom/client");
  const { QueryClientProvider } = await import("@tanstack/react-query");
  const { LocaleProvider } = await vite.ssrLoadModule("/src/i18n/provider.tsx");
  const { WorkBarSlots } = await vite.ssrLoadModule("/src/shell/WorkBar.tsx");
  const { Files } = await vite.ssrLoadModule("/src/pages/Files.tsx");
  const { queryClient } = await vite.ssrLoadModule("/src/api/session.ts");

  const root = createRoot(dom.container);
  const actionsSlot = dom.document.createElement("div");

  const mountFiles = (orgRole, wsRole, initialEntries) => {
    const workspace = {
      workspace_id: wsActiveId,
      name: "Engineering",
      effective_role: wsRole,
      lifecycle: "active",
      is_default: true,
      default_access: "write",
    };
    const org = {
      organization_id: orgId,
      name: "Acme",
      role: orgRole,
      suspended: false,
      workspaces: [workspace],
    };
    const router = createMemoryRouter(
      [
        {
          path: "*",
          element: createElement(
            QueryClientProvider,
            { client: queryClient },
            createElement(
              LocaleProvider,
              { initial: "en" },
              createElement(
                WorkBarSlots.Provider,
                { value: { title: null, actions: actionsSlot } },
                createElement(Files, {
                  org,
                  workspace,
                  tenancy: "single_organization",
                  account: accountId,
                }),
              ),
            ),
          ),
        },
      ],
      { initialEntries },
    );
    return router;
  };

  queryClient.setQueryData(["capabilities", 0, true], {
    space_files_enabled: true,
    tenancy_mode: "single_organization",
    auth_local_password: true,
    surfaces: [],
  });

  // 1. Viewer requesting ?scope=personal lands on Workspace, sees ws-sentinel.md,
  //    has no Upload button, and makes ZERO personal-usage or scope=personal requests.
  let router = mountFiles("viewer", "viewer", ["/?scope=personal"]);
  try {
    await act(async () => {
      root.render(createElement(RouterProvider, { router }));
    });
    await flush();
    assert.match(dom.container.textContent, /ws-sentinel\.md/);
    assert.doesNotMatch(dom.container.textContent, /personal-sentinel\.md/);
    assert.doesNotMatch(dom.container.textContent, /Personal/);
    assert.equal(actionsSlot.textContent.includes("Upload file"), false);
    assert.equal(
      requests.some(
        (req) =>
          req.includes("personal-usage") || req.includes("scope=personal"),
      ),
      false,
    );
  } finally {
    await act(async () => root.unmount());
    router.dispose();
  }

  // 2. Member on ?scope=personal with limit=0 sees personal-sentinel.md and Upload button is disabled.
  requests.length = 0;
  personalLimit = 0;
  queryClient.clear();
  queryClient.setQueryData(["capabilities", 0, true], {
    space_files_enabled: true,
    tenancy_mode: "single_organization",
    auth_local_password: true,
    surfaces: [],
  });
  const root2 = createRoot(dom.container);
  router = mountFiles("member", "member", ["/?scope=personal"]);
  try {
    await act(async () => {
      root2.render(createElement(RouterProvider, { router }));
    });
    await flush();
    assert.match(dom.container.textContent, /personal-sentinel\.md/);
    assert.match(dom.container.textContent, /Uploads disabled/);
    const uploadButtons = dom.findAll(
      actionsSlot,
      (node) => node.tagName === "BUTTON" && node.textContent === "Upload file",
    );
    assert.equal(uploadButtons.length, 1);
    assert.equal(uploadButtons[0].disabled, true);
  } finally {
    await act(async () => root2.unmount());
    router.dispose();
  }

  // 3. P1-1: Member opens Upload on Personal, navigates Back to Workspace -> Upload dialog closes immediately.
  requests.length = 0;
  personalLimit = 500 * 1024 ** 2;
  queryClient.clear();
  queryClient.setQueryData(["capabilities", 0, true], {
    space_files_enabled: true,
    tenancy_mode: "single_organization",
    auth_local_password: true,
    surfaces: [],
  });
  const root3 = createRoot(dom.container);
  router = mountFiles("member", "member", ["/", "/?scope=personal"]);
  try {
    await act(async () => {
      root3.render(createElement(RouterProvider, { router }));
    });
    await flush();
    const uploadButton = dom.findAll(
      actionsSlot,
      (node) => node.tagName === "BUTTON" && node.textContent === "Upload file",
    )[0];
    assert.ok(uploadButton);
    assert.equal(uploadButton.disabled, false);

    await act(async () => {
      dom.reactProps(uploadButton).onClick();
    });
    const openDialogsBeforeBack = dom.findAll(
      dom.container,
      (node) => node.tagName === "DIALOG" && node.open,
    );
    assert.equal(openDialogsBeforeBack.length, 1);
    assert.match(
      openDialogsBeforeBack[0].textContent,
      /Personal-relative path/,
    );

    // Browser Back to Workspace immediately unmounts SpaceDriveSurface and drops the Personal Upload dialog.
    await act(async () => {
      await router.navigate(-1);
    });
    await flush();
    const openDialogsAfterBack = dom.findAll(
      dom.container,
      (node) => node.tagName === "DIALOG" && node.open,
    );
    assert.equal(openDialogsAfterBack.length, 0);
    assert.match(dom.container.textContent, /ws-sentinel\.md/);
  } finally {
    await act(async () => root3.unmount());
    router.dispose();
    queryClient.clear();
  }
});

test("PromoteDialog locks its initial source version snapshot, gates Personal target on zero quota, and refreshes only target drive", async (t) => {
  const dom = createTestDom();
  const calls = [];

  const { vite } = await lifecycleHarness(t, {
    document: dom.document,
    window: dom.window,
    HTMLElement: dom.HTMLElement,
    fetch: async (input) => {
      const request =
        input instanceof globalThis.Request
          ? input
          : new globalThis.Request(input);
      const url = new URL(request.url);
      calls.push(`${request.method} ${url.pathname}${url.search}`);
      if (url.pathname === "/api/browser/auth/session") {
        return globalThis.Response.json({
          account_id: accountId,
          display_name: "Alice",
          csrf_token: "csrf-lock",
          organizations: [],
        });
      }
      if (url.pathname.endsWith("/by-path")) {
        return new globalThis.Response(null, { status: 404 });
      }
      if (url.pathname.endsWith("/promote")) {
        return globalThis.Response.json({
          path_id: pathId,
          version_id: versionId,
          size_bytes: 10,
          sha256: "abc",
          content_type: "text/plain",
        });
      }
      if (url.pathname.endsWith("/personal-usage")) {
        return globalThis.Response.json({
          used: 0,
          reserved: 0,
          limit: 0,
          max_file_size_bytes: 1024 * 1024,
        });
      }
      return globalThis.Response.json({});
    },
  });

  const { createRoot } = await import("react-dom/client");
  const { QueryClientProvider } = await import("@tanstack/react-query");
  const { LocaleProvider } = await vite.ssrLoadModule("/src/i18n/provider.tsx");
  const { revalidateSession, queryClient } = await vite.ssrLoadModule(
    "/src/api/session.ts",
  );
  const { Promotion } = await vite.ssrLoadModule(
    "/src/pages/files/PromoteDialog.tsx",
  );

  await revalidateSession();

  const workspace = {
    workspace_id: wsActiveId,
    name: "Core",
    effective_role: "admin",
    lifecycle: "active",
  };
  const org = {
    organization_id: orgId,
    name: "Acme",
    role: "admin",
    suspended: false,
    workspaces: [workspace],
  };

  // Seed source (personal) and target (workspace) query caches to verify only target is invalidated.
  const sourceKey = spaceDriveQueryKey({ scope: "personal", org: orgId });
  const targetKey = spaceDriveQueryKey({
    scope: "workspace",
    org: orgId,
    workspace: wsActiveId,
  });
  queryClient.setQueryData(sourceKey, { pages: [] });
  queryClient.setQueryData(targetKey, { pages: [] });

  const renderPromote = (sourceProp) =>
    createElement(
      QueryClientProvider,
      { client: queryClient },
      createElement(
        LocaleProvider,
        { initial: "en" },
        createElement(Promotion, {
          org,
          currentWorkspaceId: wsActiveId,
          account: accountId,
          source: sourceProp,
          close: () => {},
        }),
      ),
    );

  const root = createRoot(dom.container);
  try {
    await act(async () => {
      root.render(
        renderPromote({
          kind: "space",
          drive: { scope: "personal", org: orgId },
          path: "drafts/note.md",
          pathId,
          versionId,
        }),
      );
    });
    await flush();

    // Simulate parent re-rendering with a newer versionId while PromoteDialog stays open:
    // Promotion must remain locked to initial versionId.
    await act(async () => {
      root.render(
        renderPromote({
          kind: "space",
          drive: { scope: "personal", org: orgId },
          path: "drafts/note-v2.md",
          pathId,
          versionId: versionId2,
        }),
      );
    });

    const form = dom.findAll(
      dom.container,
      (node) => node.tagName === "FORM",
    )[0];
    // Step 1: Review destination
    await act(async () => {
      dom.reactProps(form).onSubmit({ preventDefault() {} });
    });
    await flush();
    // Step 2: Confirm copy
    await act(async () => {
      dom.reactProps(form).onSubmit({ preventDefault() {} });
    });
    await flush();

    const promoteCalls = calls.filter((entry) => entry.includes("/promote"));
    assert.equal(promoteCalls.length, 1);
    assert.ok(
      promoteCalls[0].includes(`/versions/${versionId}/promote?scope=personal`),
      promoteCalls[0],
    );
    assert.equal(queryClient.getQueryState(targetKey).isInvalidated, true);
    assert.equal(queryClient.getQueryState(sourceKey).isInvalidated, false);
  } finally {
    await act(async () => root.unmount());
  }

  // P2-2: Selecting Personal destination when personal quota is 0 disables submit and shows notice.
  const root2 = createRoot(dom.container);
  try {
    await act(async () => {
      root2.render(
        renderPromote({
          kind: "space",
          drive: { scope: "organization", org: orgId },
          path: "handbook/policy.md",
          pathId,
          versionId,
        }),
      );
    });
    await flush();
    const personalRadio = dom.findAll(
      dom.container,
      (node) =>
        node.tagName === "BUTTON" &&
        node.getAttribute("role") === "radio" &&
        node.textContent === "Personal",
    )[0];
    assert.ok(personalRadio);
    await act(async () => {
      dom.reactProps(personalRadio).onClick();
    });
    await flush();
    assert.match(dom.container.textContent, /disabled by organization policy/);
    const submitBtn = dom.findAll(
      dom.container,
      (node) =>
        node.tagName === "BUTTON" && node.getAttribute("type") === "submit",
    )[0];
    assert.equal(submitBtn.disabled, true);
  } finally {
    await act(async () => root2.unmount());
    queryClient.clear();
  }
});

test("Files SSR hides Personal drive for viewers and shows read-only Organization notice for members", async (t) => {
  const { vite } = await lifecycleHarness(t);
  const { QueryClientProvider } = await import("@tanstack/react-query");
  const { LocaleProvider } = await vite.ssrLoadModule("/src/i18n/provider.tsx");
  const { Files } = await vite.ssrLoadModule("/src/pages/Files.tsx");
  const { queryClient } = await vite.ssrLoadModule("/src/api/session.ts");

  queryClient.setQueryData(["capabilities", 0, true], {
    space_files_enabled: true,
    tenancy_mode: "single_organization",
    auth_local_password: true,
    surfaces: [],
  });

  const renderForRole = (orgRole, wsRole, url = "/") => {
    const workspace = {
      workspace_id: wsActiveId,
      name: "Engineering",
      effective_role: wsRole,
      lifecycle: "active",
      is_default: true,
      default_access: "write",
    };
    const org = {
      organization_id: orgId,
      name: "Acme",
      role: orgRole,
      suspended: false,
      workspaces: [workspace],
    };
    return renderToStaticMarkup(
      createElement(
        QueryClientProvider,
        { client: queryClient },
        createElement(
          LocaleProvider,
          { initial: "en" },
          createElement(
            MemoryRouter,
            { initialEntries: [url] },
            createElement(Files, {
              org,
              workspace,
              tenancy: "single_organization",
              account: accountId,
            }),
          ),
        ),
      ),
    );
  };

  const viewerHtml = renderForRole("viewer", "viewer", "/?scope=personal");
  assert.match(viewerHtml, />Workspace</);
  assert.match(viewerHtml, />Organization</);
  assert.doesNotMatch(viewerHtml, />Personal</);

  const memberHtml = renderForRole("member", "member", "/?scope=organization");
  assert.match(memberHtml, />Workspace</);
  assert.match(memberHtml, />Organization</);
  assert.match(memberHtml, />Personal</);
  assert.match(memberHtml, /Organization drive is read-only for your role/);

  queryClient.clear();
});

test("scoped Space Files, quota validation, and Usage & limits copy is localized in English and Chinese", () => {
  const en = translator("en");
  const zh = translator("zh");
  const keys = [
    "settings.orgLimits",
    "files.scopeWorkspace",
    "files.scopeOrganization",
    "files.scopePersonal",
    "files.promoteSpaceFile",
    "files.personalPromotion",
    "storage.sectionTitle",
    "storage.defaultPersonalTitle",
    "storage.membersTitle",
    "storage.useOrgDefault",
    "validation.defaultQuotaValue",
    "validation.memberQuotaValue",
    "members.demoteViewerPersonalWarning",
  ];
  for (const key of keys) {
    assert.notEqual(en(key), zh(key), key);
  }
  assert.equal(en("settings.limits"), "Run limits");
  assert.equal(en("settings.orgLimits"), "Usage & limits");
  assert.equal(zh("settings.limits"), "运行限制");
  assert.equal(zh("settings.orgLimits"), "用量与限制");
  assert.notEqual(
    en("validation.defaultQuotaValue"),
    en("validation.memberQuotaValue"),
  );
  assert.notEqual(
    zh("validation.defaultQuotaValue"),
    zh("validation.memberQuotaValue"),
  );
  assert.match(
    zh("members.removeOrganizationMemberPersonalDetail", { name: "Alice" }),
    /个人网盘/,
  );
  assert.match(zh("members.demoteViewerPersonalWarning"), /个人网盘/);
});

test("workspace socket refreshes org/personal files on recovery and organization hints, not routine workspace hints", async (t) => {
  const { Event, EventTarget } = globalThis;
  const timers = new Map();
  let timerSeq = 0;
  const host = Object.assign(new EventTarget(), {
    document: Object.assign(new EventTarget(), { visibilityState: "visible" }),
    navigator: { onLine: true },
    location: new URL("https://owlspace.test/app/files"),
    matchMedia() {
      return Object.assign(new EventTarget(), { matches: false });
    },
    setTimeout(callback) {
      timers.set(++timerSeq, callback);
      return timerSeq;
    },
    clearTimeout(id) {
      timers.delete(id);
    },
  });
  const client = new QueryClient();
  const scope = { org: orgId, workspace: wsActiveId };
  const wsFilesKey = workspaceKey(scope, "files");
  const orgFilesKey = spaceDriveQueryKey({ scope: "organization", org: orgId });
  const personalFilesKey = spaceDriveQueryKey({
    scope: "personal",
    org: orgId,
  });
  const personalUsageKey = ["personal-file-usage", orgId];
  const orgUsageKey = ["organization-usage", orgId];
  const orgScopedKeys = [
    orgFilesKey,
    personalFilesKey,
    personalUsageKey,
    orgUsageKey,
  ];
  const seedAll = () => {
    client.setQueryData(wsFilesKey, { pages: [] });
    for (const key of orgScopedKeys) client.setQueryData(key, { fresh: true });
  };
  const tick = async () => {
    for (let i = 0; i < 12; i++) await Promise.resolve();
  };

  const sockets = [];
  const waiting = [];
  const stop = startWorkspaceSocket(
    wsActiveId,
    {
      revalidate: () => new Promise((resolve) => waiting.push(resolve)),
      status: () => {},
      refresh: async () => {},
      observe: (isCurrent) =>
        workspaceVisibilityRefresh(client, scope, isCurrent),
    },
    host,
    (url) => {
      const socket = {
        url,
        close() {
          this.closed = true;
          this.onclose?.();
        },
      };
      sockets.push(socket);
      return socket;
    },
  );
  t.after(() => {
    stop();
    client.clear();
  });

  // 1. Transport open recovery refreshes both workspace and org/personal file caches.
  seedAll();
  sockets[0].onopen();
  await tick();
  waiting.shift()(true);
  await tick();
  assert.equal(client.getQueryState(wsFilesKey).isInvalidated, true);
  for (const key of orgScopedKeys) {
    assert.equal(client.getQueryState(key).isInvalidated, true, String(key));
  }

  // 2. Routine scope=workspace hint refreshes workspace files, never org/personal files or quotas.
  seedAll();
  sockets[0].onmessage({ data: '{"scope":"workspace"}' });
  await tick();
  waiting.shift()(true);
  await tick();
  assert.equal(client.getQueryState(wsFilesKey).isInvalidated, true);
  for (const key of orgScopedKeys) {
    assert.equal(client.getQueryState(key).isInvalidated, false, String(key));
  }

  // 3. Organization hint refreshes org/personal files and quota caches.
  seedAll();
  sockets[0].onmessage({ data: '{"scope":"organization"}' });
  await tick();
  waiting.shift()(true);
  await tick();
  assert.equal(client.getQueryState(wsFilesKey).isInvalidated, true);
  for (const key of orgScopedKeys) {
    assert.equal(client.getQueryState(key).isInvalidated, true, String(key));
  }

  // 4. Transport close -> reconnect recovery refreshes org/personal files and quota caches.
  seedAll();
  sockets[0].onclose();
  await tick();
  for (const [id, callback] of [...timers]) {
    timers.delete(id);
    callback();
  }
  assert.equal(sockets.length, 2);
  sockets[1].onopen();
  await tick();
  waiting.shift()(true);
  await tick();
  assert.equal(client.getQueryState(wsFilesKey).isInvalidated, true);
  for (const key of orgScopedKeys) {
    assert.equal(client.getQueryState(key).isInvalidated, true, String(key));
  }

  // 5. Window focus recovery refreshes org/personal files and quota caches.
  const waitingFocus = [];
  const stopFocus = startWorkspaceSocket(
    wsActiveId,
    {
      revalidate: () => new Promise((resolve) => waitingFocus.push(resolve)),
      status: () => {},
      refresh: async () => {},
      observe: (isCurrent) =>
        workspaceVisibilityRefresh(client, scope, isCurrent),
    },
    host,
    (url) => ({ url, close() {} }),
  );
  t.after(stopFocus);
  seedAll();
  host.dispatchEvent(new Event("focus"));
  await tick();
  waitingFocus.shift()(true);
  await tick();
  assert.equal(client.getQueryState(wsFilesKey).isInvalidated, true);
  for (const key of orgScopedKeys) {
    assert.equal(client.getQueryState(key).isInvalidated, true, String(key));
  }
});

test("Personal uploads and Promote-to-Personal gate conservatively while personal usage is pending or errored", async (t) => {
  const dom = createTestDom();
  const jsonResponse = (body, status = 200) =>
    new globalThis.Response(JSON.stringify(body), {
      status,
      headers: { "content-type": "application/json" },
    });

  let usageDeferred = Promise.withResolvers();
  let usageMode = "deferred";
  const { vite } = await lifecycleHarness(t, {
    document: dom.document,
    window: dom.window,
    HTMLElement: dom.HTMLElement,
    fetch: async (input) => {
      const request =
        input instanceof globalThis.Request
          ? input
          : new globalThis.Request(input);
      const url = request.url;
      if (url.includes("/capabilities")) {
        return jsonResponse({
          space_files_enabled: true,
          tenancy_mode: "single_organization",
          auth_local_password: true,
          surfaces: [],
        });
      }
      if (url.includes("/space-files/personal-usage")) {
        if (usageMode === "deferred") return usageDeferred.promise;
        if (usageMode === "error") {
          return jsonResponse(
            {
              error: { code: "unavailable", message: "Usage service offline" },
            },
            503,
          );
        }
        return jsonResponse({ used: 128, reserved: 0, limit: null });
      }
      if (url.includes("/space-files?scope=personal")) {
        return jsonResponse({
          paths: [
            {
              path_id: pathId,
              canonical_path: "drafts/private.md",
              revision: 1,
              created_at: "2026-01-01T00:00:00Z",
              updated_at: "2026-01-01T00:00:00Z",
            },
          ],
          next_after: null,
        });
      }
      if (url.includes(`/space-files/${pathId}?scope=personal`)) {
        return jsonResponse({
          path_id: pathId,
          canonical_path: "drafts/private.md",
          revision: 1,
          created_at: "2026-01-01T00:00:00Z",
          updated_at: "2026-01-01T00:00:00Z",
          current_version: {
            version_id: versionId,
            size_bytes: 128,
            content_type: "text/markdown",
            sha256: "a".repeat(64),
            created_at: "2026-01-01T00:00:00Z",
          },
        });
      }
      return jsonResponse({});
    },
  });
  const { createRoot } = await import("react-dom/client");
  const { QueryClientProvider } = await import("@tanstack/react-query");
  const { LocaleProvider } = await vite.ssrLoadModule("/src/i18n/provider.tsx");
  const { Files } = await vite.ssrLoadModule("/src/pages/Files.tsx");
  const { Promotion } = await vite.ssrLoadModule(
    "/src/pages/files/PromoteDialog.tsx",
  );
  const { WorkBarSlots } = await vite.ssrLoadModule("/src/shell/WorkBar.tsx");
  const { queryClient } = await vite.ssrLoadModule("/src/api/session.ts");
  queryClient.setDefaultOptions({ queries: { retry: false } });

  const workspace = {
    workspace_id: wsActiveId,
    name: "Engineering",
    effective_role: "admin",
    lifecycle: "active",
    is_default: true,
    default_access: "write",
  };
  const org = {
    organization_id: orgId,
    name: "Acme",
    role: "admin",
    suspended: false,
    workspaces: [workspace],
  };

  // 1. Files page on Personal drive: Upload stays disabled while personal-usage is pending and on error,
  // provides a Retry button, and enables once a successful snapshot arrives.
  queryClient.clear();
  queryClient.setQueryData(["capabilities", 0, true], {
    space_files_enabled: true,
    tenancy_mode: "single_organization",
    auth_local_password: true,
    surfaces: [],
  });
  const actionsSlot = dom.document.createElement("div");
  const router = createMemoryRouter(
    [
      {
        path: "/files",
        element: createElement(Files, {
          org,
          workspace,
          tenancy: "single_organization",
          account: accountId,
        }),
      },
    ],
    { initialEntries: ["/files?scope=personal"] },
  );
  const root = createRoot(dom.container);
  try {
    await act(async () => {
      root.render(
        createElement(
          QueryClientProvider,
          { client: queryClient },
          createElement(
            LocaleProvider,
            { initial: "en" },
            createElement(
              WorkBarSlots.Provider,
              { value: { title: null, actions: actionsSlot } },
              createElement(RouterProvider, { router }),
            ),
          ),
        ),
      );
    });
    await flush();

    const uploadBtn = () =>
      dom.findAll(
        actionsSlot,
        (node) =>
          node.tagName === "BUTTON" && node.textContent === "Upload file",
      )[0];
    assert.ok(uploadBtn());
    assert.equal(
      uploadBtn().disabled,
      true,
      "Upload must remain disabled while personal usage is pending",
    );

    // Reject personal usage request -> Upload stays disabled and Retry button renders.
    await act(async () => {
      usageDeferred.resolve(
        jsonResponse(
          { error: { code: "unavailable", message: "Usage service offline" } },
          503,
        ),
      );
    });
    await flush();
    assert.equal(uploadBtn().disabled, true);
    assert.match(dom.container.textContent, /could not complete the request/);
    const retryBtn = dom.findAll(
      dom.container,
      (node) => node.tagName === "BUTTON" && node.textContent === "Retry",
    )[0];
    assert.ok(retryBtn, "Personal usage error must render a Retry button");

    // Outward Promote and Delete remain available even while personal uploads are gated.
    const fileRow = dom.findAll(
      dom.container,
      (node) =>
        node.tagName === "BUTTON" && node.textContent.includes("private.md"),
    )[0];
    await act(async () => {
      dom.reactProps(fileRow).onClick();
    });
    await flush();
    const drawerButtons = dom
      .findAll(dom.container, (node) => node.tagName === "BUTTON")
      .map((node) => node.textContent);
    assert.ok(drawerButtons.includes("Promote / Copy"));
    assert.ok(drawerButtons.includes("Delete path"));
    assert.equal(drawerButtons.includes("Upload new version"), false);

    // Retry succeeds with unlimited quota -> Upload enables cleanly.
    usageMode = "ok";
    await act(async () => {
      dom.reactProps(retryBtn).onClick();
    });
    await flush();
    assert.equal(uploadBtn().disabled, false);
  } finally {
    await act(async () => root.unmount());
    queryClient.clear();
  }

  // 2. PromoteDialog: pending/errored personal usage gates Personal target, offers Retry,
  // and clears error immediately when switching away from Personal.
  usageDeferred = Promise.withResolvers();
  usageMode = "deferred";
  const root2 = createRoot(dom.container);
  try {
    await act(async () => {
      root2.render(
        createElement(
          QueryClientProvider,
          { client: queryClient },
          createElement(
            LocaleProvider,
            { initial: "en" },
            createElement(Promotion, {
              org,
              currentWorkspaceId: wsActiveId,
              account: accountId,
              source: {
                kind: "space",
                drive: { scope: "organization", org: orgId },
                path: "handbook/policy.md",
                pathId,
                versionId,
              },
              close: () => {},
            }),
          ),
        ),
      );
    });
    await flush();

    const radio = (label) =>
      dom.findAll(
        dom.container,
        (node) =>
          node.tagName === "BUTTON" &&
          node.getAttribute("role") === "radio" &&
          node.textContent === label,
      )[0];
    const submitBtn = () =>
      dom.findAll(
        dom.container,
        (node) =>
          node.tagName === "BUTTON" && node.getAttribute("type") === "submit",
      )[0];

    await act(async () => {
      dom.reactProps(radio("Personal")).onClick();
    });
    await flush();
    assert.equal(
      submitBtn().disabled,
      true,
      "Promote-to-Personal must stay disabled while usage snapshot is pending",
    );

    usageMode = "error";
    await act(async () => {
      usageDeferred.resolve(
        jsonResponse(
          { error: { code: "unavailable", message: "Usage service offline" } },
          503,
        ),
      );
    });
    await flush();
    assert.equal(submitBtn().disabled, true);
    assert.match(dom.container.textContent, /could not complete the request/);

    // Leaving Personal target immediately clears the personal-usage error and re-enables Submit.
    await act(async () => {
      dom.reactProps(radio("Workspace")).onClick();
    });
    await flush();
    assert.doesNotMatch(
      dom.container.textContent,
      /could not complete the request/,
    );
    assert.equal(submitBtn().disabled, false);

    // Switching back to Personal and clicking Retry with an ok response enables Submit.
    await act(async () => {
      dom.reactProps(radio("Personal")).onClick();
    });
    await flush();
    usageMode = "ok";
    const retryPromote = dom.findAll(
      dom.container,
      (node) => node.tagName === "BUTTON" && node.textContent === "Retry",
    )[0];
    assert.ok(retryPromote);
    await act(async () => {
      dom.reactProps(retryPromote).onClick();
    });
    await flush();
    assert.equal(submitBtn().disabled, false);
  } finally {
    await act(async () => root2.unmount());
    queryClient.clear();
  }
});

test("OrganizationStorageQuotas discards stale tail pages and in-flight pagination when page 1 changes", async (t) => {
  const dom = createTestDom();
  const jsonResponse = (body, status = 200) =>
    new globalThis.Response(JSON.stringify(body), {
      status,
      headers: { "content-type": "application/json" },
    });

  const m1 = "00000000-0000-4000-8000-000000000101";
  const m2 = "00000000-0000-4000-8000-000000000102";
  const m3 = "00000000-0000-4000-8000-000000000103";

  let page1DefaultQuota = 500;
  let page1Used = 100;
  let page3Deferred = null;

  const makeUsage = ({
    members,
    nextMemberAfter,
    defaultQuota = page1DefaultQuota,
    used = page1Used,
  }) => ({
    space_files: { used, reserved: 0, limit: null },
    space_file_drives: {
      organization: { used: 0, reserved: 0, limit: null },
      workspace: { used: 0, reserved: 0, limit: null },
      personal: { used, reserved: 0, limit: null },
      external_bytes: 0,
      default_personal_file_quota_bytes: defaultQuota,
      workspaces: [],
      next_workspace_after: null,
      members,
      next_member_after: nextMemberAfter,
    },
  });

  const { vite } = await lifecycleHarness(t, {
    document: dom.document,
    window: dom.window,
    HTMLElement: dom.HTMLElement,
    fetch: async (input) => {
      const request =
        input instanceof globalThis.Request
          ? input
          : new globalThis.Request(input);
      const url = request.url;
      if (url.includes("/members")) {
        return jsonResponse([
          { account_id: m1, display_name: "Alice", role: "owner" },
          { account_id: m2, display_name: "Bob", role: "member" },
          { account_id: m3, display_name: "Carol", role: "member" },
        ]);
      }
      if (url.includes("member_after=cursor-1")) {
        return jsonResponse(
          makeUsage({
            members: [{ account_id: m2, used: 50, reserved: 0, limit: 500 }],
            nextMemberAfter: "cursor-2",
          }),
        );
      }
      if (url.includes("member_after=cursor-2")) {
        page3Deferred = Promise.withResolvers();
        return page3Deferred.promise;
      }
      if (url.includes("/usage")) {
        return jsonResponse(
          makeUsage({
            members: [
              {
                account_id: m1,
                used: page1Used,
                reserved: 0,
                limit: page1DefaultQuota,
              },
            ],
            nextMemberAfter: "cursor-1",
          }),
        );
      }
      return jsonResponse({});
    },
  });
  const { createRoot } = await import("react-dom/client");
  const { QueryClientProvider } = await import("@tanstack/react-query");
  const { LocaleProvider } = await vite.ssrLoadModule("/src/i18n/provider.tsx");
  const { OrganizationStorageQuotas } = await vite.ssrLoadModule(
    "/src/pages/files/OrganizationStorageQuotas.tsx",
  );
  const { organizationUsageKey } =
    await vite.ssrLoadModule("/src/api/files.ts");
  const { queryClient } = await vite.ssrLoadModule("/src/api/session.ts");
  queryClient.setDefaultOptions({ queries: { retry: false } });

  const org = {
    organization_id: orgId,
    name: "Acme",
    role: "owner",
    suspended: false,
    workspaces: [],
  };

  queryClient.clear();
  const root = createRoot(dom.container);
  try {
    await act(async () => {
      root.render(
        createElement(
          QueryClientProvider,
          { client: queryClient },
          createElement(
            LocaleProvider,
            { initial: "en" },
            createElement(OrganizationStorageQuotas, { org, editable: true }),
          ),
        ),
      );
    });
    await flush();
    assert.match(dom.container.textContent, /Alice/);
    assert.doesNotMatch(dom.container.textContent, /Bob/);

    // Load page 2 -> Bob appears with inherited quota (not Custom).
    const loadMoreBtn = () =>
      dom.findAll(
        dom.container,
        (node) =>
          node.tagName === "BUTTON" && node.textContent === "Load more members",
      )[0];
    await act(async () => {
      dom.reactProps(loadMoreBtn()).onClick();
    });
    await flush();
    assert.match(dom.container.textContent, /Bob/);
    assert.doesNotMatch(dom.container.textContent, /Custom/);

    // Refetch page 1 with unchanged IDs, cursor, and default quota (only used bytes changed):
    // expanded tail page (Bob) stays intact.
    page1Used = 250;
    await act(async () => {
      await queryClient.invalidateQueries({
        queryKey: organizationUsageKey(orgId),
      });
    });
    await flush();
    assert.match(dom.container.textContent, /Bob/);

    // Start in-flight page 3 request, then change default_personal_file_quota_bytes on page 1:
    // stale tail page (Bob) is dropped immediately (never falsely marked Custom),
    // and resolving the obsolete in-flight page 3 (Carol) is ignored.
    await act(async () => {
      dom.reactProps(loadMoreBtn()).onClick();
    });
    await flush();
    assert.ok(page3Deferred);

    page1DefaultQuota = 1024;
    await act(async () => {
      await queryClient.invalidateQueries({
        queryKey: organizationUsageKey(orgId),
      });
    });
    await flush();
    assert.doesNotMatch(dom.container.textContent, /Bob/);
    assert.doesNotMatch(dom.container.textContent, /Custom/);

    await act(async () => {
      page3Deferred.resolve(
        jsonResponse(
          makeUsage({
            members: [{ account_id: m3, used: 10, reserved: 0, limit: 500 }],
            nextMemberAfter: null,
            defaultQuota: 500,
          }),
        ),
      );
    });
    await flush();
    assert.doesNotMatch(dom.container.textContent, /Carol/);
    assert.doesNotMatch(dom.container.textContent, /Bob/);
  } finally {
    await act(async () => root.unmount());
    queryClient.clear();
  }
});
