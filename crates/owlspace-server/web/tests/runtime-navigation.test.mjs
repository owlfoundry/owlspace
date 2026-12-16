import assert from "node:assert/strict";
import { test } from "node:test";
import { safeReturn } from "../src/routes.ts";
import { workspaceCapabilities } from "../src/api/capabilities.ts";
import { isSettingPage, visibleSettings } from "../src/shell/settings.ts";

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

test("workspace return paths reject pre-0.1 aliases and retain canonical settings", () => {
  const org = "0194f320-0001-7000-8000-000000000000";
  const workspace = "0194f320-0002-7000-8000-000000000000";
  for (const root of [`/${workspace}`, `/${org}/${workspace}`]) {
    for (const suffix of [
      "overview",
      "fleet",
      "settings/connections",
      "settings/cloud",
      "settings/my-machines",
      "members",
      "automation",
      "webhooks",
      "account",
      "credentials",
    ]) {
      assert.equal(safeReturn(`${root}/${suffix}`), null);
    }
    for (const suffix of [
      "",
      "/boards",
      "/settings",
      "/settings/agents",
      "/settings/machines?setup=local",
      "/settings/account",
      "/settings/credentials",
    ]) {
      assert.equal(safeReturn(`${root}${suffix}`), `${root}${suffix}`);
    }
  }
  assert.equal(isSettingPage("members"), true);
  assert.equal(safeReturn("/account/credentials"), "/account/credentials");
});
