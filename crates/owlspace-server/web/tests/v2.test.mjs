import { Buffer } from "node:buffer";
import assert from "node:assert/strict";
import { test } from "node:test";
import {
  cloudAgentCapabilities,
  workspaceCapabilities,
} from "../src/api/capabilities.ts";
import {
  cloudBaseUrl,
  cloudWebhookSecret,
  connectionUpdate,
  a13nEnvironment,
  bindingRequest,
} from "../src/api/cloud.ts";
import { resolveLocale, languageTag } from "../src/i18n/locale.ts";
import { en } from "../src/i18n/en.ts";
import { zh } from "../src/i18n/zh.ts";
import { schedulePreview } from "../src/pages/automation/timing.ts";
import { translator } from "../src/i18n/translate.ts";

const authority = (
  role,
  effective_role,
  lifecycle = "active",
  suspended = false,
) => workspaceCapabilities({ role, suspended }, { effective_role, lifecycle });
test("management surface visibility and lifecycle write restrictions", () => {
  assert.equal(authority("viewer", "viewer").workspaceMember, false);
  assert.equal(authority("member", "viewer").organizationMember, true);
  assert.equal(authority("member", "member").workspaceWrite, true);
  assert.equal(authority("member", "member").webhooks, false);
  assert.equal(authority("member", "admin").workspaceManage, true);
  for (const role of ["admin", "owner"]) {
    const flags = authority(role, "admin");
    assert.equal(flags.organizationAdmin, true);
    assert.equal(flags.webhooks, true);
    assert.equal(flags.organizationWrite, true);
  }
  assert.equal(authority("admin", "admin", "archived").workspaceWrite, false);
  assert.equal(authority("admin", "admin", "archived").organizationWrite, true);
  const suspended = authority("owner", "admin", "active", true);
  assert.equal(suspended.organizationWrite, false);
  assert.equal(suspended.workspaceWrite, false);
  assert.equal(suspended.webhooks, true);
});

test("cloud connections validate provider input and distinguish omitted and cleared fields", () => {
  assert.equal(
    cloudBaseUrl("https://example.net/mount/"),
    "https://example.net/mount",
  );
  for (const value of [
    "ftp://example.net",
    "https://u:p@example.net",
    "/relative",
    "https://example.net?q=i",
    "https://",
  ])
    assert.equal(cloudBaseUrl(value), null);
  const current = {
    name: "Visible",
    provider_kind: "a13n_service",
    base_url: "https://example.net/mount",
    external_scope_id: "old",
  };
  const unchanged = {
    name: "Visible",
    baseUrl: "https://example.net/mount",
    scope: "old",
    key: "",
  };
  assert.deepEqual(connectionUpdate(current, unchanged), {});
  assert.throws(
    () => connectionUpdate(current, { ...unchanged, scope: "" }),
    /new API key/,
  );
  assert.deepEqual(
    connectionUpdate(current, { ...unchanged, scope: "", key: "replacement" }),
    { external_scope_id: null, api_key: "replacement" },
  );
  assert.deepEqual(
    connectionUpdate(
      { ...current, provider_kind: "openai_agents" },
      { ...unchanged, scope: "ignored", baseUrl: "forbidden" },
    ),
    {},
  );
  assert.deepEqual(
    connectionUpdate(
      { ...current, provider_kind: "anthropic_managed" },
      { ...unchanged, scope: "next", baseUrl: "forbidden", key: "replacement" },
    ),
    { external_scope_id: "next", api_key: "replacement" },
  );
  assert.equal(
    cloudWebhookSecret(`whsec_${Buffer.alloc(25, 42).toString("base64")}`),
    true,
  );
  assert.equal(
    cloudWebhookSecret(`whsec_${Buffer.alloc(12, 42).toString("base64")}`),
    false,
  );
  assert.equal(cloudWebhookSecret("whsec_" + "_".repeat(32)), false);
});

test("A13N environment modes use the matching wire field", () => {
  assert.deepEqual(a13nEnvironment("thread_instance", "x"), {
    mode: "thread_instance",
    environment_id: "x",
  });
  assert.deepEqual(a13nEnvironment("run_existing", "x"), {
    mode: "run_existing",
    environment_id: "x",
  });
  assert.deepEqual(a13nEnvironment("run_fresh", "x"), {
    mode: "run_fresh",
    template_id: "x",
  });
  assert.deepEqual(a13nEnvironment("run_none", "x"), { mode: "run_none" });
  assert.deepEqual(a13nEnvironment("agent_default", "x"), {
    mode: "agent_default",
  });
});

test("binding payloads preserve provider fields and reject unavailable required resources", () => {
  const agents = [{ id: "agent-1" }];
  const a13n = {
    provider_kind: "a13n_service",
    remote_agent_id: "agent-1",
    environment: { mode: "run_existing", environment_id: "existing" },
  };
  const a13nCatalog = {
    provider_kind: a13n.provider_kind,
    agents,
    environments: [{ id: "existing" }],
  };
  assert.deepEqual(bindingRequest(a13n, a13nCatalog, true), {
    binding: a13n,
    auto_approve: true,
  });
  assert.equal(
    bindingRequest(a13n, { ...a13nCatalog, environments: [] }, true),
    null,
  );

  const claude = {
    provider_kind: "anthropic_managed",
    remote_agent_id: "agent-1",
    version: 3,
    environment_id: "env-1",
    vault_ids: ["vault-1"],
    resources: [{ type: "file", file_id: "file-1" }],
  };
  const claudeCatalog = {
    provider_kind: claude.provider_kind,
    agents,
    environments: [{ id: "env-1" }],
  };
  assert.deepEqual(bindingRequest(claude, claudeCatalog, false), {
    binding: claude,
    auto_approve: false,
  });
  assert.equal(
    bindingRequest(
      { ...claude, environment_id: "missing" },
      claudeCatalog,
      false,
    ),
    null,
  );

  const openai = {
    provider_kind: "openai_agents",
    remote_agent_id: "agent-1",
    environment: {
      type: "template",
      environment_template_id: "template-1",
      override: { container_size: "large", desktop_enabled: false },
    },
  };
  const openaiCatalog = {
    provider_kind: openai.provider_kind,
    agents,
    environment_templates: [{ id: "template-1" }],
  };
  const result = bindingRequest(openai, openaiCatalog, false);
  assert.deepEqual(result, { binding: openai, auto_approve: false });
  assert.deepEqual(result.binding.environment.override, {
    container_size: "large",
    desktop_enabled: false,
  });
  assert.equal(Object.hasOwn(result.binding.environment, "settings"), false);
  assert.equal(bindingRequest(openai, claudeCatalog, false), null);
});

test("locale resolution never treats Traditional Chinese as Simplified", () => {
  for (const tag of ["zh", "zh-CN", "zh-SG", "zh-Hans-CN"])
    assert.equal(resolveLocale([tag]), "zh");
  for (const tag of ["zh-TW", "zh-HK", "zh-Hant", "en-US"])
    assert.equal(resolveLocale([tag]), "en");
  assert.equal(resolveLocale(["fr-FR", "zh-SG"]), "zh");
  assert.equal(languageTag("zh"), "zh-Hans");
});

test("catalogs have the same keys and interpolation slots", () => {
  assert.deepEqual(Object.keys(en).sort(), Object.keys(zh).sort());
  const slots = (text) =>
    [...text.matchAll(/\{(\w+)\}/g)].map((match) => match[1]).sort();
  for (const key of Object.keys(en)) {
    assert.ok(en[key].trim() && zh[key].trim(), key);
    assert.deepEqual(slots(en[key]), slots(zh[key]), key);
  }
});

const cloudAuthority = (
  role,
  effective_role,
  lifecycle,
  owner,
  suspended = false,
) =>
  cloudAgentCapabilities(
    { role, suspended },
    { effective_role, lifecycle },
    owner,
  );

test("archived cloud Agents allow cleanup but not creation, re-issue, or bind", () => {
  assert.deepEqual(cloudAuthority("member", "member", "archived", true), {
    canWrite: false,
    canCleanup: true,
    canUnbind: true,
  });
  assert.deepEqual(cloudAuthority("admin", "admin", "archived", false), {
    canWrite: false,
    canCleanup: true,
    canUnbind: false,
  });
  for (const access of [
    cloudAuthority("member", "viewer", "archived", true),
    cloudAuthority("member", "admin", "archived", false),
    cloudAuthority("viewer", "viewer", "active", true),
    cloudAuthority("owner", "admin", "deleted", true),
  ])
    assert.deepEqual(access, {
      canWrite: false,
      canCleanup: false,
      canUnbind: false,
    });
  assert.deepEqual(cloudAuthority("owner", "admin", "active", true, true), {
    canWrite: false,
    canCleanup: true,
    canUnbind: true,
  });
  assert.deepEqual(cloudAuthority("member", "member", "active", true), {
    canWrite: true,
    canCleanup: true,
    canUnbind: true,
  });
});

test("schedule previews describe simple cron patterns without misreading complex ones", () => {
  const cron = (cron_expr) => ({ kind: "cron", cron_expr });
  assert.equal(
    schedulePreview(cron("0 9 * * 1-5"), "UTC", "en"),
    "Every weekday · 09:00 UTC",
  );
  assert.equal(
    schedulePreview(cron("15 17 * * MON-FRI"), "Asia/Shanghai", "zh"),
    "每工作日 · 17:15 Asia/Shanghai",
  );
  assert.equal(
    schedulePreview(cron("5 7 * * *"), "UTC", "zh"),
    "每天 · 07:05 UTC",
  );
  assert.equal(
    schedulePreview(cron("0 9 1 * 1-5"), "UTC", "en"),
    "Cron · 0 9 1 * 1-5 · UTC",
  );
  assert.equal(schedulePreview(cron(" "), "UTC", "en"), null);
  assert.equal(
    schedulePreview({ kind: "interval", interval_seconds: 900 }, "UTC", "zh"),
    "每 15 分钟",
  );
  assert.equal(
    schedulePreview({ kind: "interval", interval_seconds: 0 }, "UTC", "en"),
    null,
  );
  assert.match(
    schedulePreview(
      { kind: "once", once_at: "2026-12-13T09:00:00Z" },
      "America/New_York",
      "zh",
    ),
    /^仅一次 · .*09:00 UTC$/,
  );
});

test("core labels and interpolated context are presented in Simplified Chinese", () => {
  const t = translator("zh");
  assert.deepEqual(
    [
      t("nav.inbox"),
      t("nav.channels"),
      t("nav.dms"),
      t("theme.light"),
      t("theme.dark"),
      t("theme.system"),
      t("notice.needs_action"),
      t("notice.mention"),
      t("notice.system"),
      t("notice.update"),
      t("notice.done"),
      t("notice.decision"),
      t("cardInspector.resolveGate"),
      t("credentials.cliSignInCode"),
      t("common.copy"),
      t("common.copied"),
    ],
    [
      "收件箱",
      "频道",
      "私信",
      "浅色",
      "深色",
      "跟随系统",
      "待处理",
      "提及",
      "系统",
      "更新",
      "已完成",
      "待人工决策",
      "完成决策",
      "CLI 登录码",
      "复制",
      "已复制",
    ],
  );
  assert.equal(
    t("guard.effective", { value: 15, source: t("guard.source.system") }),
    "当前生效：15 · 系统默认",
  );
});
