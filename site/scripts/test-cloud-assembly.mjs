import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import path from "node:path";
import test from "node:test";
import { URL } from "node:url";
import { LOCALES, localeMeta } from "../src/i18n/schema.ts";

const dist = new URL("../dist/", import.meta.url);
const read = (file) => readFileSync(new URL(file, dist), "utf8");

// The Cloud assembler inserts HTML by replacing these exact strings.
test("Cloud sign-in can be inserted once in every static entry page", () => {
  const pages = readdirSync(dist, { recursive: true }).filter(
    (file) => path.basename(file) === "index.html",
  );
  assert.ok(pages.length >= LOCALES.length);
  for (const file of pages) {
    assert.equal(
      read(file).split('<div class="header-actions">').length,
      2,
      file,
    );
  }
});

for (const locale of LOCALES) {
  test(`${locale}: Cloud pricing can be inserted before the FAQ`, () => {
    const html = read(`${localeMeta(locale).prefix.slice(1)}index.html`);
    assert.equal(
      html.split('<section class="wide-shell faq" id="faq"').length,
      2,
    );
    assert.doesNotMatch(html, /\bid="pricing"/);
    assert.match(html, /\bhref="https:\/\/owlspace\.app\/app\/"/);
  });
}
