import assert from "node:assert/strict";
import { existsSync, readdirSync, readFileSync } from "node:fs";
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

function assertPageSlots(html, file, expected) {
  const actual = [];
  for (const [tag] of html.matchAll(
    /<[a-z][\w:-]*(?:[^"'<>]|"[^"]*"|'[^']*')*>/gi,
  )) {
    for (const [, name, value] of tag.matchAll(
      /\s([^\s=/>]+)(?:="([^"]*)")?/g,
    )) {
      if (!name.startsWith("data-cloud-")) continue;
      // Astro emits empty markers; React may serialize the same presence marker as true.
      const key = name.slice("data-cloud-".length);
      actual.push(value && value !== "true" ? `${key}=${value}` : key);
    }
  }
  assert.deepEqual(
    actual.sort(),
    expected.sort(),
    `${file}: exact whole-page Cloud slot inventory`,
  );
}

function slotTags(html, tag, name, value) {
  const assignment = value === undefined ? '(?:="[^"]*")?' : `="${value}"`;
  return [
    ...html.matchAll(
      new RegExp(
        `<${tag}\\b[^>]*\\s${name}${assignment}(?=[\\s/>])[^>]*>`,
        "g",
      ),
    ),
  ].map(([opening]) => opening);
}

function oneSlot(html, file, tag, name, value) {
  const tags = slotTags(html, tag, name, value);
  assert.equal(
    tags.length,
    1,
    `${file}: exactly one ${tag}[${name}${value === undefined ? "" : `=${value}`}]`,
  );
  return tags[0];
}

function slotRegion(html, file, tag, name, value) {
  const opening = oneSlot(html, file, tag, name, value);
  const start = html.indexOf(opening);
  const closing = `</${tag}>`;
  const end = html.indexOf(closing, start + opening.length);
  assert.ok(end >= 0, `${file}: close the ${name} ${tag}`);
  return html.slice(start, end + closing.length);
}

function attr(tag, name) {
  return tag.match(new RegExp(`\\s${name}="([^"]*)"`, "i"))?.[1];
}

function assertLanguages(header, file, current, destinations) {
  const details =
    header.match(/<details\b[^>]*>\s*<summary\b[^>]*>[\s\S]*?<\/details>/g) ??
    [];
  assert.equal(details.length, 1, `${file}: native header language disclosure`);
  const menu = slotRegion(details[0], file, "ul", "data-cloud-languages");
  const links = slotTags(menu, "a", "data-locale");
  assert.equal(
    links.length,
    destinations.length,
    `${file}: language link count`,
  );
  for (const [locale, href] of destinations) {
    const link = oneSlot(menu, file, "a", "data-locale", locale);
    assert.equal(attr(link, "href"), href, `${file}: ${locale} destination`);
    assert.equal(attr(link, "hreflang"), localeMeta(locale).hreflang, file);
    assert.equal(
      attr(link, "aria-current"),
      locale === current ? "page" : undefined,
      file,
    );
  }
}

function assertNav(header, file, role, links) {
  const nav = slotRegion(header, file, "nav", "data-cloud-nav", role);
  assert.equal(slotTags(nav, "a", "data-cloud-nav").length, links.length, file);
  for (const [slot, href] of links) {
    assert.equal(
      attr(oneSlot(nav, file, "a", "data-cloud-nav", slot), "href"),
      href,
      `${file}: ${slot} destination`,
    );
  }
}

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
    .filter((file) => file.endsWith(".html"))
    .map((file) => file.replaceAll(path.sep, "/"));
  assert.ok(pages.length > LOCALES.length);
  for (const file of pages) {
    const html = read(file);
    const hasSuggestion = file === "index.html";
    assert.equal(
      slotTags(html, "aside", "data-language-suggestion").length,
      hasSuggestion ? 1 : 0,
      `${file}: English landing locale suggestion only`,
    );
    const expected = [
      "shell=document",
      "shell=head",
      "script=theme",
      "script=header-controls",
    ];
    if (path.basename(file) !== "index.html") {
      // The 404 shares BaseLayout but has no assembled header or footer.
      assertPageSlots(html, file, expected);
      continue;
    }
    const landing = landingFiles.has(file);
    const ctaSlots = landing
      ? ["header", "hero", "deploy", "finale", "footer"]
      : ["header", "footer"];
    expected.push(
      "shell=skip-link",
      "shell=header",
      "shell=footer",
      "footer-product",
      "footer-link=faq",
      "footer-link=compare",
      ...ctaSlots.flatMap((slot) => [`cta=${slot}`, "cta-label"]),
    );
    if (hasSuggestion) expected.push("script=locale-suggestion");
    if (landing)
      expected.push(
        "nav=landing",
        "nav=mechanism",
        "nav=capabilities",
        "nav=deploy",
        "nav=faq",
        "languages",
        "link=availability",
        "hero-action=secondary",
        "hero-links",
        "hero-note",
        "section=faq",
        "section-index=faq",
        "section-index=finale",
      );
    if (guideFiles.has(file))
      expected.push("nav=guide", "nav=overview", "nav=compare", "languages");
    if (file === "privacy/index.html") expected.push("privacy-notice");
    assertPageSlots(html, file, expected);
    oneSlot(html, file, "html", "data-cloud-shell", "document");
    const head = slotRegion(html, file, "head", "data-cloud-shell", "head");
    const header = slotRegion(
      html,
      file,
      "header",
      "data-cloud-shell",
      "header",
    );
    const footer = slotRegion(
      html,
      file,
      "footer",
      "data-cloud-shell",
      "footer",
    );
    const skip = oneSlot(html, file, "a", "data-cloud-shell", "skip-link");
    assert.equal(attr(skip, "href"), "#main", file);
    oneSlot(header, file, "a", "data-cloud-cta", "header");
    oneSlot(footer, file, "a", "data-cloud-cta", "footer");
    oneSlot(head, file, "meta", "property", "og:locale");
    const sheets = slotTags(head, "link", "rel", "stylesheet").map((tag) =>
      attr(tag, "href"),
    );
    assert.ok(
      sheets.length > 0 && new Set(sheets).size === sheets.length,
      `${file}: unique shell stylesheets`,
    );
    for (const href of sheets) {
      assert.ok(
        href?.startsWith("/") &&
          !href.startsWith("//") &&
          existsSync(new URL(href.slice(1), dist)),
        `${file}: built local stylesheet ${href}`,
      );
    }
    const scripts = [
      ["theme", "/theme-init.js"],
      ["header-controls", "/header-controls.js"],
    ];
    if (hasSuggestion) scripts.push(["locale-suggestion", "/locale-init.js"]);
    assert.equal(
      slotTags(head, "script", "data-cloud-script").length,
      scripts.length,
      file,
    );
    for (const [role, src] of scripts) {
      const opening = oneSlot(head, file, "script", "data-cloud-script", role);
      assert.equal(attr(opening, "src"), src, file);
      assert.ok(
        head.includes(`${opening}</script>`),
        `${file}: external ${role} script`,
      );
    }
    const product = slotRegion(footer, file, "ul", "data-cloud-footer-product");
    const faq = slotRegion(
      product,
      file,
      "li",
      "data-cloud-footer-link",
      "faq",
    );
    assert.match(faq, /href="\/(?:[a-z-]+\/)?#faq"/);
    const compare = slotRegion(
      footer,
      file,
      "li",
      "data-cloud-footer-link",
      "compare",
    );
    assert.match(compare, /<a\b[^>]*\bhref="\/(?:[a-z-]+\/)?compare\/"[^>]*>/);
    assert.match(compare, /\bhreflang="[^"]+"/);
    assert.doesNotMatch(product, /data-cloud-footer-link="compare"/);
    assert.equal(
      slotTags(html, "p", "data-cloud-privacy-notice").length,
      file === "privacy/index.html" ? 1 : 0,
      file,
    );
    assert.doesNotMatch(
      html,
      /sales@owlspace\.app|(?:href|src)="\/(?:_cloud\/|ingest\/e\/)|href="\/(?:[a-z-]+\/)?pricing(?:\/|")/,
      file,
    );
    assertTextOnlyCtaAnchors(html, file, ctaSlots);
  }
});

for (const locale of LOCALES) {
  test(`${locale}: Landing page exposes frozen Cloud pricing, nav, and hero slots`, () => {
    const file = `${localeMeta(locale).prefix.slice(1)}index.html`;
    const html = read(file);
    const header = slotRegion(
      html,
      file,
      "header",
      "data-cloud-shell",
      "header",
    );
    assertNav(header, file, "landing", [
      ["mechanism", "#mechanism"],
      ["capabilities", "#capabilities"],
      ["deploy", "#deploy"],
      ["faq", "#faq"],
    ]);
    assertLanguages(
      header,
      file,
      locale,
      LOCALES.map((code) => [code, localeMeta(code).prefix]),
    );
    const faq = slotRegion(html, file, "section", "data-cloud-section", "faq");
    assert.equal(
      attr(oneSlot(faq, file, "section", "data-cloud-section", "faq"), "id"),
      "faq",
    );
    for (const role of ["faq", "finale"]) {
      assert.equal(
        attr(
          oneSlot(html, file, "span", "data-cloud-section-index", role),
          "aria-hidden",
        ),
        "true",
        file,
      );
    }
    oneSlot(faq, file, "span", "data-cloud-section-index", "faq");
    const fallback = oneSlot(
      html,
      file,
      "a",
      "data-cloud-hero-action",
      "secondary",
    );
    assert.equal(
      attr(fallback, "href"),
      "https://github.com/owlfoundry/owlspace",
      file,
    );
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

test("All Guide pages expose semantic nav and language slots and preserve the app action", () => {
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
      const header = slotRegion(
        html,
        file,
        "header",
        "data-cloud-shell",
        "header",
      );
      assertNav(header, file, "guide", [
        ["overview", localeMeta(locale).prefix],
        ["compare", guidePath(locale, "compare")],
      ]);
      assertLanguages(
        header,
        file,
        locale,
        GUIDE_LOCALES.map((code) => [code, guidePath(code, slug)]),
      );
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
