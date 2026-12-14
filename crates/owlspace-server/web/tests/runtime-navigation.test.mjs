import assert from "node:assert/strict";
import { test } from "node:test";
import { workspaceCapabilities } from "../src/api/capabilities.ts";
import {
  isSettingPage,
  legacyRuntimeRoute,
  visibleSettings,
} from "../src/shell/settings.ts";

test("Runtime navigation uses independent organization and workspace grants", () => {
  const cases = [
    ["owner", "viewer", ["agents", "connections", "machines"]],
    ["admin", "admin", ["agents", "connections", "machines"]],
    ["member", "viewer", ["machines"]],
    ["member", "member", ["agents", "machines"]],
    ["viewer", "member", ["agents"]],
    ["viewer", "viewer", []],
  ];
  for (const [role, effective_role, expected] of cases) {
    for (const lifecycle of ["active", "archived"]) {
      const access = workspaceCapabilities(
        { role, suspended: false },
        { effective_role, lifecycle },
      );
      assert.deepEqual(
        visibleSettings(access)
          .filter((entry) => entry.group === "settings.runtime")
          .map((entry) => entry.page),
        expected,
      );
    }
  }
});

test("legacy fleet links resolve to canonical Runtime destinations", () => {
  for (const [section, reference, search, page] of [
    ["fleet", undefined, "", "agents"],
    ["settings", "my-machines", "", "machines"],
    ["settings", "cloud", "", "connections"],
    ["settings", "connections", "?type=local", "machines"],
  ]) {
    assert.equal(legacyRuntimeRoute(section, reference, search), page);
    assert.ok(isSettingPage(page));
  }
  assert.equal(isSettingPage("cloud"), false);
  assert.equal(
    legacyRuntimeRoute("settings", "connections", "?type=cloud"),
    null,
  );
  assert.equal(legacyRuntimeRoute("settings", "machines"), null);
});
