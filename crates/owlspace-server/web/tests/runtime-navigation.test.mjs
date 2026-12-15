import assert from "node:assert/strict";
import { test } from "node:test";
import { URLSearchParams } from "node:url";
import { workspaceCapabilities } from "../src/api/capabilities.ts";
import {
  isSettingPage,
  legacyRuntimeRoute,
  legacyRuntimeSearch,
  visibleSettings,
} from "../src/shell/settings.ts";

test("Runtime navigation uses independent organization and workspace grants", () => {
  const cases = [
    ["owner", "viewer", ["agents", "machines"]],
    ["admin", "admin", ["agents", "machines"]],
    ["member", "viewer", []],
    ["member", "member", ["agents", "machines"]],
    ["viewer", "member", ["agents", "machines"]],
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
        [...expected, "connectors"],
      );
    }
  }
});

test("legacy settings aliases preserve machine, setup and return deep links", () => {
  for (const ref of ["connections", "cloud", "my-machines"]) {
    assert.equal(legacyRuntimeRoute("settings", ref), "machines");
    assert.equal(isSettingPage(ref), false);
    const params = new URLSearchParams(
      legacyRuntimeSearch(
        "settings",
        ref,
        "?connection=c&machine=m&setup=1&return=agents&other=value",
      ),
    );
    assert.equal(params.get("connection"), "c");
    assert.equal(params.get("machine"), "m");
    assert.equal(
      params.get("setup"),
      ref === "my-machines" ? "local" : "cloud",
    );
    assert.equal(params.get("return"), "agents");
    assert.equal(params.get("other"), "value");
  }
  assert.equal(
    legacyRuntimeSearch("settings", "connections", "?type=local&setup=1"),
    "setup=local",
  );
  assert.equal(
    legacyRuntimeSearch("settings", "connections", "?setup=local"),
    "setup=local",
  );
  assert.equal(legacyRuntimeRoute("fleet"), "agents");
  assert.equal(legacyRuntimeRoute("settings", "machines"), null);
});
