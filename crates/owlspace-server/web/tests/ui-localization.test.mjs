import assert from "node:assert/strict";
import { test } from "node:test";
import { en } from "../src/i18n/en.ts";
import { zh } from "../src/i18n/zh.ts";
import { translator } from "../src/i18n/translate.ts";

test("catalogs have the same keys and interpolation slots", () => {
  assert.deepEqual(Object.keys(en).sort(), Object.keys(zh).sort());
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

test("settings and runtime states have distinct localized scope and action copy", () => {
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
});

test("Agent roster and DM actions localize readiness, history, and dynamic Details labels", () => {
  const keys = [
    "runtime.message",
    "runtime.messageAgent",
    "runtime.viewConversation",
    "runtime.messageReadOnly",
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
