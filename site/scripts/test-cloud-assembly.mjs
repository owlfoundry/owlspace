import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import path from "node:path";
import test from "node:test";
import { URL } from "node:url";
import { LOCALES, localeMeta } from "../src/i18n/schema.ts";

const dist = new URL("../dist/", import.meta.url);
const read = (file) => readFileSync(new URL(file, dist), "utf8");

// Frozen Cloud assembly contract shared with owlspace-cloud/worker/scripts/assemble.mjs.
test("Every static entry page exposes uniform Cloud header, CTA span, and footer product slots", () => {
  const pages = readdirSync(dist, { recursive: true }).filter(
    (file) => path.basename(file) === "index.html",
  );
  assert.ok(pages.length >= LOCALES.length);
  for (const file of pages) {
    const html = read(file);
    assert.equal(html.split('<div class="header-actions">').length, 2, file);
    assert.equal(html.split("data-cloud-footer-product").length, 2, file);
    assert.equal(html.split('data-cloud-cta="header"').length, 2, file);
    assert.doesNotMatch(html, /sales@owlspace\.app/, file);

    // Every Cloud CTA wraps its text inside data-cloud-cta-label so session-hint.js preserves sibling icons.
    const ctas = [
      ...html.matchAll(
        /<a\b[^>]*\bdata-cloud-cta="[^"]+"[^>]*>([\s\S]*?)<\/a>/g,
      ),
    ];
    assert.ok(ctas.length >= 2, `${file}: header and footer Cloud CTAs`);
    for (const [full, inner] of ctas) {
      assert.match(full, /\bhref="https:\/\/owlspace\.app\/app\/"/, file);
      assert.match(inner, /\bdata-cloud-cta-label\b/, file);
    }
  }
});

for (const locale of LOCALES) {
  test(`${locale}: Landing page exposes frozen Cloud pricing, nav, and hero slots`, () => {
    const html = read(`${localeMeta(locale).prefix.slice(1)}index.html`);
    assert.equal(
      html.split('<section class="wide-shell faq" id="faq"').length,
      2,
    );
    assert.equal(html.split('data-cloud-nav="faq"').length, 2);
    assert.equal(html.split("data-cloud-hero-links").length, 2);
    assert.equal(html.split('data-cloud-cta="hero"').length, 2);
    assert.equal(html.split('data-cloud-cta="finale"').length, 2);
    assert.doesNotMatch(html, /\bid="pricing"/);
    assert.match(html, /\bhref="https:\/\/owlspace\.app\/app\/"/);
  });
}
