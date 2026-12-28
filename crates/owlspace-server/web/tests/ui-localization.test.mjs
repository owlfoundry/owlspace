import assert from "node:assert/strict";
import { test } from "node:test";
import { en } from "../src/i18n/en.ts";
import { zh } from "../src/i18n/zh.ts";
import { translator } from "../src/i18n/translate.ts";

test("catalogs have identical keys and matching interpolation slots in non-empty entries", () => {
  assert.deepEqual(Object.keys(zh).sort(), Object.keys(en).sort());
  const slots = (text) =>
    [...text.matchAll(/\{(\w+)\}/g)].map((match) => match[1]).sort();
  for (const key of Object.keys(en)) {
    assert.ok(en[key].trim() && zh[key].trim(), key);
    assert.deepEqual(slots(en[key]), slots(zh[key]), key);
  }
});

test("locale translators substitute localized context in the selected catalog", () => {
  for (const [locale, catalog] of [
    ["en", en],
    ["zh", zh],
  ]) {
    const t = translator(locale);
    const source = t("guard.source.system");
    assert.equal(source, catalog["guard.source.system"]);
    assert.equal(
      t("guard.effective", { value: 15, source }),
      catalog["guard.effective"]
        .replace("{value}", "15")
        .replace("{source}", source),
    );
  }
});

test("settings, runtime and storage states have distinct localized scope and action copy", () => {
  for (const locale of ["en", "zh"]) {
    const t = translator(locale);
    assert.equal(
      new Set([
        t("settings.personal"),
        t("settings.workspace"),
        t("settings.organization"),
      ]).size,
      3,
    );
    assert.equal(
      new Set([
        t("runtime.noMachinesAttached"),
        t("runtime.noMachinesAvailable"),
        t("runtime.noAgentsYet"),
      ]).size,
      3,
    );
    assert.match(t("groups.memberCount", { count: 17 }), /17/);
    assert.match(
      t("settings.backNamed", { workspace: "Research" }),
      /Research/,
    );
  }
  assert.equal(translator("zh")("runtime.noAgentsYet"), "尚无 Agent");

  const enTranslator = translator("en");
  const zhTranslator = translator("zh");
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
    assert.notEqual(enTranslator(key), zhTranslator(key), key);
  }
  assert.equal(enTranslator("settings.limits"), "Run limits");
  assert.equal(enTranslator("settings.orgLimits"), "Usage & limits");
  assert.equal(zhTranslator("settings.limits"), "运行限额");
  assert.equal(zhTranslator("settings.orgLimits"), "用量与限额");
  assert.notEqual(
    enTranslator("validation.defaultQuotaValue"),
    enTranslator("validation.memberQuotaValue"),
  );
  assert.notEqual(
    zhTranslator("validation.defaultQuotaValue"),
    zhTranslator("validation.memberQuotaValue"),
  );
  assert.match(
    zhTranslator("members.removeOrganizationMemberPersonalDetail", {
      name: "Alice",
    }),
    /个人文件/,
  );
  assert.match(zhTranslator("members.demoteViewerPersonalWarning"), /个人文件/);
  assert.equal(zhTranslator("files.scopeWorkspace"), "当前工作区");
  assert.equal(zhTranslator("files.scopeOrganization"), "组织共享");
  assert.equal(zhTranslator("files.scopePersonal"), "个人文件");
  assert.equal(zhTranslator("storage.personalDrive"), "个人文件");
  assert.equal(enTranslator("settings.agentContext"), "Agent Guidelines");
  assert.equal(zhTranslator("settings.agentContext"), "Agent 上下文");
  assert.equal(zhTranslator("nav.forAgents"), "Agent 上下文");
  assert.equal(zhTranslator("role.viewer"), "查看者");
  assert.equal(
    zhTranslator("webhooks.noWorkspaceWebhooks"),
    "本工作区暂未另建订阅",
  );
});

test("Simplified Chinese distinguishes OwlSpace Machines from browser and OAuth devices", () => {
  const deviceKeys = new Set([
    "install.device",
    "runtimeAccounts.writeRequired",
    "runtimeAccounts.deviceInstructions",
    "runtimeAccounts.openDevice",
    "runtimeAccounts.login.running",
  ]);
  for (const [key, value] of Object.entries(zh)) {
    assert.doesNotMatch(value, /网盘|账户|智能体|计算机|凭证|吊销|[“”]/, key);
    if (!deviceKeys.has(key)) assert.doesNotMatch(value, /设备/, key);
  }
  assert.equal(zh["runtime.enrollMachineTitle"], "注册机器");
  assert.equal(zh["fleet.attachToWorkspace"], "关联到工作区");
  assert.equal(zh["fleet.detach"], "解除工作区关联");
  assert.match(zh["fleet.enrollNote"], /本地 Harness/);
  assert.match(zh["install.device"], /设备/);
  assert.match(zh["runtimeAccounts.openDevice"], /设备码/);
});

test("Agent roster and DM actions localize readiness, history, and dynamic Details labels", () => {
  const keys = [
    "runtime.message",
    "runtime.messageAgent",
    "runtime.viewConversation",
    "runtime.messageReadOnly",
    "runtime.messageDmUnavailable",
    "runtime.messageOwnerReadOnly",
    "runtime.messageNoAttention",
    "runtime.messageUnverified",
    "runtime.messageChecking",
    "runtime.openingConversation",
    "runtime.attentionReady",
    "runtime.attentionUnavailable",
  ];
  const english = translator("en");
  const chinese = translator("zh");
  for (const key of keys) assert.notEqual(chinese(key), english(key), key);
  assert.equal(
    english("runtime.detailsForAgent", { name: "Release" }),
    "Details for Release",
  );
  assert.match(
    chinese("runtime.detailsForAgent", { name: "Release" }),
    /Release/,
  );
  assert.match(
    chinese("runtime.desiredHarness", { harness: "Codex" }),
    /Codex/,
  );
});
