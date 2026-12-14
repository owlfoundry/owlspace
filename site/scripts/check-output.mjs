import assert from "node:assert/strict";
import console from "node:console";
import { readFileSync } from "node:fs";
import { URL } from "node:url";
import { LOCALES, localeMeta, localeUrl } from "../src/i18n/schema.ts";

const read = (path) =>
  readFileSync(new URL(`../dist/${path}`, import.meta.url), "utf8");
const sitemap = read("sitemap-0.xml");
const urls = sitemap.match(/<url>.*?<\/url>/gs) ?? [];
assert.equal(urls.length, LOCALES.length, "one sitemap entry per locale");
assert.ok(read("llms.txt").includes("https://owlspace.app/"), "llms.txt");

const cloudRuntimeIcons = ["/runtimes/anthropic.svg", "/runtimes/openai.svg"];
const inlineStyle = /<style[\s>]|\sstyle\s*=/i;
for (const icon of cloudRuntimeIcons) {
  const svg = read(icon.slice(1));
  assert.doesNotMatch(svg, inlineStyle, `${icon}: inline style`);
  assert.doesNotMatch(svg, /\bdata:/i, `${icon}: data URL`);
}

for (const code of LOCALES) {
  const { htmlLang, dir, ogLocale, prefix } = localeMeta(code);
  const html = read(`${prefix.slice(1)}index.html`);
  assert.ok(
    html.includes(`<html lang="${htmlLang}" dir="${dir}" data-theme="light">`),
    code,
  );
  assert.ok(html.includes(`rel="canonical" href="${localeUrl(code)}"`), code);
  assert.ok(html.includes(`property="og:locale" content="${ogLocale}"`), code);
  assert.ok(
    html.includes('property="og:image:type" content="image/png"'),
    code,
  );
  assert.ok(html.includes('name="twitter:site" content="@owlspace_app"'), code);
  assert.ok(html.includes('href="/apple-touch-icon.png"'), code);
  assert.ok(html.includes('href="/favicon-192.png"'), code);
  const expectedOg =
    code === "zh"
      ? "https://owlspace.app/og-image-zh.png"
      : "https://owlspace.app/og-image.png";
  assert.ok(html.includes(`property="og:image" content="${expectedOg}"`), code);
  assert.ok(html.includes('"@type":"FAQPage"'), code);
  assert.ok(html.includes('href="mailto:hello@owlspace.app"'), code);
  assert.ok(html.includes('id="faq"'), code);
  assert.ok(html.includes(`"inLanguage":"${htmlLang}"`), code);
  assert.ok(html.includes('src="/theme-init.js"'), code);
  assert.equal(
    html.includes('src="/locale-init.js"'),
    code === "en",
    `${code}: locale-init.js`,
  );
  assert.match(
    html,
    /<script type="module" src="\/_astro\/.+?\.js"><\/script>/,
    code,
  );
  assert.doesNotMatch(html, inlineStyle, `${code}: inline style`);
  assert.doesNotMatch(html, /\bdata:/i, `${code}: data URL`);
  for (const icon of cloudRuntimeIcons)
    assert.ok(html.includes(`src="${icon}"`), `${code}: ${icon}`);
  for (const [, tag, attrs] of html.matchAll(/(<script([^>]*)>)/gi)) {
    assert.match(
      attrs,
      /\bsrc="\/(?!\/)|^\s*type="application\/ld\+json"$/,
      `${code}: ${tag} violates the site CSP`,
    );
  }
  const footer = html.match(/<footer\b[^>]*>[\s\S]*?<\/footer>/)?.[0];
  assert.ok(footer, `${code}: footer`);
  assert.deepEqual(
    [...footer.matchAll(/href="([^"]+)"/g)].map((match) => match[1]),
    [
      prefix,
      "https://owlfoundry.org",
      "https://github.com/owlfoundry/owlspace",
      "https://discord.gg/b2B6SgHyxb",
      "https://x.com/owlspace_app",
      "https://github.com/owlfoundry/owlspace/tree/main/spec",
      "mailto:hello@owlspace.app",
    ],
    `${code}: footer links`,
  );
  const languageList = html.match(
    /<ul id="header-languages"[^>]*>[\s\S]*?<\/ul>/,
  )?.[0];
  assert.ok(languageList, `${code}: header language list`);
  for (const locale of LOCALES)
    assert.ok(
      languageList.includes(`href="${localeMeta(locale).prefix}"`),
      `${code}: header link for ${locale}`,
    );
  assert.match(html, /<bdi[^>]*dir="ltr"[^>]*>\s*@Space\s*<\/bdi>/, code);
  assert.match(html, /@Scribe/, `${code}: Agent DM handle`);
  assert.ok(html.includes('id="story-campaign-card"'), `${code}: story Card`);
  assert.equal(
    [...html.matchAll(/href="#story-campaign-card"/g)].length,
    2,
    `${code}: both workflow examples link to Card #21`,
  );
  const sitemapEntry = urls.find((url) =>
    url.includes(`<loc>${localeUrl(code)}</loc>`),
  );
  assert.ok(sitemapEntry, code);
  const alternates = [
    ...LOCALES.map((locale) => [
      localeMeta(locale).hreflang,
      localeUrl(locale),
    ]),
    ["x-default", localeUrl("en")],
  ];
  for (const [lang, href] of alternates) {
    for (const content of [html, sitemapEntry])
      assert.ok(
        content.includes(`hreflang="${lang}" href="${href}"`),
        `${code}: ${lang}`,
      );
  }
}

console.log(
  `Verified ${LOCALES.length} locale pages, sitemap, and CSP-compatible assets.`,
);
