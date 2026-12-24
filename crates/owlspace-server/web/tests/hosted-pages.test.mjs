import assert from "node:assert/strict";
import { test } from "node:test";
import { URL } from "node:url";
import {
  pageManagementHref,
  publishableFolders,
  publishedPageHref,
  workspacePageSource,
} from "../src/api/page-paths.ts";
import { lifecycleHarness } from "./lifecycle-harness.mjs";

test("Hosted Pages API rejects unsafe paths before fetch and scopes same-origin requests", async (t) => {
  const response = { items: [] };
  const scope = {
    org: "org",
    workspace: "workspace",
    account: "account",
    basePath: "/api/example/pages/",
  };
  const calls = [];
  const { vite } = await lifecycleHarness(t, {
    fetch: async (input, options) => {
      if (
        typeof input !== "string" &&
        new URL(input.url).pathname === "/api/browser/auth/session"
      )
        return globalThis.Response.json({
          account_id: scope.account,
          organizations: [],
          csrf_token: "pages-proof",
        });
      const { body, ...request } = options;
      calls.push([
        input,
        body === undefined ? request : { ...request, body: JSON.parse(body) },
      ]);
      return globalThis.Response.json(response);
    },
  });
  const { revalidateSession, queryClient } = await vite.ssrLoadModule(
    "/src/api/session.ts",
  );
  t.after(() => queryClient.clear());
  const { listPages, configurePage, unpublishPages } =
    await vite.ssrLoadModule("/src/api/pages.ts");
  await revalidateSession();

  for (const basePath of [
    "https://elsewhere.test/pages",
    "//elsewhere.test/pages",
    "/\\elsewhere.test/pages",
    "/api//pages",
    "/api/%2f%2felsewhere.test",
    "/api/../pages",
    "/api/%2e%2e/pages",
    "/api/pages?redirect=elsewhere.test",
    "/api/pages#section",
    "/api/pages\n",
  ]) {
    await assert.rejects(
      listPages({ ...scope, basePath }),
      { status: 502 },
      basePath,
    );
  }
  await assert.rejects(listPages({ ...scope, account: "other" }), {
    name: "AbortError",
  });
  assert.deepEqual(calls, []);

  const transport = {
    credentials: "same-origin",
    redirect: "error",
    cache: "no-store",
  };
  const ids = { organization_id: scope.org, workspace_id: scope.workspace };
  const headers = {
    "x-owlspace-csrf": "pages-proof",
    "content-type": "application/json",
  };
  assert.deepEqual(await listPages(scope, "after&more"), response);
  await configurePage(scope, "page/id", {
    request_key: "configure-1",
    organization_id: "other-org",
    workspace_id: "other-workspace",
  });
  await unpublishPages(scope, ["page-1"]);
  assert.deepEqual(calls, [
    [
      "/api/example/pages?organization_id=org&workspace_id=workspace&cursor=after%26more",
      { method: "GET", ...transport },
    ],
    [
      "/api/example/pages/page%2Fid",
      {
        method: "PATCH",
        ...transport,
        headers,
        body: { request_key: "configure-1", ...ids },
      },
    ],
    [
      "/api/example/pages/unpublish",
      {
        method: "POST",
        ...transport,
        headers,
        body: { ...ids, page_ids: ["page-1"] },
      },
    ],
  ]);
});

test("Hosted Pages distinguishes management links from published links", () => {
  assert.equal(
    pageManagementHref("/status?section=pages"),
    "/status?section=pages",
  );
  assert.equal(pageManagementHref("//elsewhere.test/"), undefined);
  assert.equal(pageManagementHref("https://elsewhere.test/"), undefined);
  assert.equal(
    publishedPageHref("https://pages.example.test/demo"),
    "https://pages.example.test/demo",
  );
  assert.equal(publishedPageHref("javascript:invalid"), undefined);
  assert.equal(
    publishedPageHref("https://user:secret@pages.example.test/demo"),
    undefined,
  );
});

test("Workspace source URIs escape path segments and derive distinct folders", () => {
  assert.equal(
    workspacePageSource("workspace", "one/50% #.md"),
    "space://workspace/one/50%25%20%23.md",
  );
  assert.deepEqual(
    publishableFolders([
      "one/a.md",
      "one/nested/site.html",
      "one/nested/page.html",
      "readme.md",
      "one-more/index.html",
    ]),
    ["one", "one/nested", "one-more"],
  );
});
