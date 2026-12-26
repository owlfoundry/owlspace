import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import path from "node:path";
import test from "node:test";
import { URL } from "node:url";
import {
  guideLocale,
  guidePath,
  GUIDE_LOCALES,
  GUIDE_SLUGS,
} from "../src/guides/routes.ts";
import { LOCALES, localeMeta } from "../src/i18n/schema.ts";

const dist = new URL("../dist/", import.meta.url);
const read = (file) => readFileSync(new URL(file, dist), "utf8");
const landingFiles = new Set(
  LOCALES.map((locale) => `${localeMeta(locale).prefix.slice(1)}index.html`),
);
const guideFiles = new Set(
  GUIDE_LOCALES.flatMap((locale) =>
    GUIDE_SLUGS.map((slug) => `${guidePath(locale, slug).slice(1)}index.html`),
  ),
);
const guideAction = /<a\b[^>]*\sdata-guide-cta-action(?=[\s=>])[^>]*>/g;
const absoluteAppHref = 'href="https://owlspace.app/app/"';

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
    const guideActionCount = guideFiles.has(file) ? 1 : 0;
    assert.equal(
      appAnchors.filter((anchor) => [...anchor.matchAll(guideAction)].length)
        .length,
      guideActionCount,
      `${file}: only guide pages have a guide action`,
    );
    assert.equal(
      appAnchors.length,
      expectedSlots.length + guideActionCount,
      `${file}: every Cloud app anchor is a marked CTA or the guide action`,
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
    assert.match(html, /<span\b[^>]*data-cloud-hero-links[^>]*><\/span>/);
    const note =
      html.match(/<ul\b[^>]*data-cloud-hero-note[^>]*>([\s\S]*?)<\/ul>/g) ?? [];
    assert.equal(note.length, 1, `${locale}: exactly one semantic hero note`);
    assert.equal([...note[0].matchAll(/<li>/g)].length, 3);
    assert.match(note[0], /BSD-3-Clause CLI.*AGPLv3 core/);
    const runtime = html.match(
      /class="wide-shell runtime-guides"[\s\S]*?<\/div>/,
    )?.[0];
    for (const slug of ["compare", "runtime-accounts"]) {
      assert.ok(
        runtime?.includes(`href="${guidePath(guideLocale(locale), slug)}"`),
      );
    }
    assert.doesNotMatch(html, /data-owl-cli|class="cli-copy-button"/);
    assert.match(html, /macOS · Linux · Windows \(PowerShell\)/);
    assert.equal([...html.matchAll(/class="cli-workflow-index"/g)].length, 3);
    assert.doesNotMatch(html, /\bid="pricing"/);
  });
}

test("Guide CTA reaches the hosted app from previews without changing Cloud CTA slots", () => {
  for (const locale of GUIDE_LOCALES) {
    for (const slug of GUIDE_SLUGS) {
      const file = `${guidePath(locale, slug).slice(1)}index.html`;
      const html = read(file);
      const slot =
        html.match(
          /<section\b[^>]*\bdata-guide-cta\b[^>]*>[\s\S]*?<\/section>/g,
        ) ?? [];
      assert.equal(slot.length, 1, file);
      const actions = [...slot[0].matchAll(guideAction)];
      assert.equal(actions.length, 1, file);
      assert.ok(actions[0][0].includes(absoluteAppHref), file);
      assert.doesNotMatch(slot[0], /data-cloud-cta|#pricing/);

      // Cloud assembly can localize the guide action without changing its label or CTA slots.
      const assembled = slot[0].replace(guideAction, (anchor) =>
        anchor.replace(absoluteAppHref, 'href="/app/"'),
      );
      const [assembledAction] = assembled.matchAll(guideAction);
      assert.ok(assembledAction[0].includes('href="/app/"'), file);
      assert.doesNotMatch(
        assembled,
        /href="https:\/\/owlspace\.app\/app\/?"/,
        file,
      );
      assert.match(html, /<details class="language-control"><summary[^>]*>/);
      if (slug.startsWith("agents/")) {
        for (const asset of ["install.sh", "install.ps1"]) {
          assert.ok(
            html.includes(
              `https://github.com/owlfoundry/owlspace/releases/latest/download/${asset}`,
            ),
            `${file}: ${asset}`,
          );
        }
      }
    }
  }
});
