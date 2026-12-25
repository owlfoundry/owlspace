import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import path from "node:path";
import test from "node:test";
import { URL } from "node:url";
import { LOCALES, localeMeta } from "../src/i18n/schema.ts";

const dist = new URL("../dist/", import.meta.url);
const read = (file) => readFileSync(new URL(file, dist), "utf8");
const landingFiles = new Set(
  LOCALES.map((locale) => `${localeMeta(locale).prefix.slice(1)}index.html`),
);

function assertTextOnlyCtaAnchors(html, file, expectedSlots) {
  const ctas = [
    ...html.matchAll(
      /<a\b[^>]*\bdata-cloud-cta="([^"]+)"[^>]*>([\s\S]*?)<\/a>/g,
    ),
  ];
  assert.deepEqual(
    ctas.map(([, slot]) => slot),
    expectedSlots,
    `${file}: exact Cloud CTA slot sequence`,
  );

  const labelSpansInPage = [
    ...html.matchAll(/<span\b[^>]*\bdata-cloud-cta-label\b[^>]*>/g),
  ];
  assert.equal(
    labelSpansInPage.length,
    expectedSlots.length,
    `${file}: zero stray data-cloud-cta-label outside marked CTAs`,
  );

  for (const [full, slot, inner] of ctas) {
    assert.match(
      full,
      /\bhref="https:\/\/owlspace\.app\/app\/"/,
      `${file} (${slot}): points to canonical Cloud app URL`,
    );
    const labels = [
      ...inner.matchAll(
        /<span\b[^>]*\bdata-cloud-cta-label\b[^>]*>([\s\S]*?)<\/span>/g,
      ),
    ];
    assert.equal(
      labels.length,
      1,
      `${file} (${slot}): contains exactly one data-cloud-cta-label span`,
    );
    const labelText = labels[0][1];
    assert.ok(
      labelText.trim().length > 0,
      `${file} (${slot}): CTA label span is non-empty`,
    );
    assert.doesNotMatch(
      labelText,
      /[<>]/,
      `${file} (${slot}): CTA label span must be pure text with zero SVG or child tags`,
    );
  }

  // Classify every https://owlspace.app/app/ link so unmarked formal CTAs cannot slip past.
  const appAnchors = [
    ...html.matchAll(
      /<a\b[^>]*\bhref="https:\/\/owlspace\.app\/app\/"[^>]*>[\s\S]*?<\/a>/g,
    ),
  ].map(([anchor]) => anchor);
  if (landingFiles.has(file)) {
    const availabilityChips = appAnchors.filter((anchor) =>
      /\bdata-cloud-link="availability"/.test(anchor),
    );
    assert.equal(
      availabilityChips.length,
      1,
      `${file}: exactly one classified Hero availability status chip`,
    );
    assert.doesNotMatch(
      availabilityChips[0],
      /\bdata-cloud-cta(?:-label)?\b/,
      `${file}: availability status chip preserves live status text instead of session-hint CTA replacement`,
    );
    assert.equal(
      appAnchors.length,
      expectedSlots.length + 1,
      `${file}: every Cloud app anchor is either a marked CTA or the single availability chip`,
    );
  } else {
    assert.equal(
      appAnchors.length,
      expectedSlots.length,
      `${file}: every Cloud app anchor on guide/legal pages is a marked CTA`,
    );
  }
}

// Frozen Cloud assembly contract shared with owlspace-cloud/worker/scripts/assemble.mjs.
test("Every static entry page exposes uniform Cloud header, pure-text CTA spans, and footer product slots", () => {
  const pages = readdirSync(dist, { recursive: true })
    .filter((file) => path.basename(file) === "index.html")
    .map((file) => file.replaceAll(path.sep, "/"));
  assert.ok(pages.length > LOCALES.length);
  for (const file of pages) {
    const html = read(file);
    assert.equal(html.split('<div class="header-actions">').length, 2, file);
    assert.equal(html.split("data-cloud-footer-product").length, 2, file);
    assert.doesNotMatch(html, /sales@owlspace\.app/, file);
    assertTextOnlyCtaAnchors(
      html,
      file,
      landingFiles.has(file)
        ? ["header", "hero", "deploy", "finale", "footer"]
        : ["header", "footer"],
    );
  }
});

for (const locale of LOCALES) {
  test(`${locale}: Landing page exposes frozen Cloud pricing, nav, and hero slots`, () => {
    const file = `${localeMeta(locale).prefix.slice(1)}index.html`;
    const html = read(file);
    assert.equal(
      html.split('<section class="wide-shell faq" id="faq"').length,
      2,
    );
    assert.equal(html.split('data-cloud-nav="faq"').length, 2);
    assert.equal(html.split("data-cloud-hero-links").length, 2);
    assert.doesNotMatch(html, /\bid="pricing"/);
  });
}
