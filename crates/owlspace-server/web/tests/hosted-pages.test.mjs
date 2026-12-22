import assert from "node:assert/strict";
import { test } from "node:test";
import {
  pageApiPath,
  pageManagementHref,
  publishableFolders,
  publishedPageHref,
  workspacePageSource,
} from "../src/api/page-paths.ts";

test("Hosted Pages sends credentials only to literal origin-root API paths", () => {
  assert.equal(pageApiPath("/api/example/pages/"), "/api/example/pages");
  for (const unsafe of [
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
    assert.equal(pageApiPath(unsafe), undefined, unsafe);
  }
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
