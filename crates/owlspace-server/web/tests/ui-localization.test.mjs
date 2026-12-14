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
