import assert from "node:assert/strict";
import console from "node:console";
import { readFileSync } from "node:fs";
import { URL } from "node:url";
import { LOCALES, localeMeta, localeUrl } from "../src/i18n/schema.ts";

const read = (path) =>
  readFileSync(new URL(`../dist/${path}`, import.meta.url), "utf8");

// Read attributes from Astro's generated tags, independent of order and quoting.
function attributes(text) {
  return Object.fromEntries(
    Array.from(
      text.matchAll(/([^\s=]+)(?:\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s]+)))?/g),
      ([, key, double, single, bare]) => [
        key.toLowerCase(),
        double ?? single ?? bare ?? "",
      ],
    ),
  );
}

function tags(markup, element) {
  return Array.from(
    markup.matchAll(/<([\w:-]+)((?:\s+(?:[^"'<>]|"[^"]*"|'[^']*')*)?)\/?\s*>/g),
    ([, name, attrs]) => [name.toLowerCase(), attributes(attrs)],
  ).filter(([name]) => !element || name === element);
}

const urls = read("sitemap-0.xml").match(/<url>.*?<\/url>/gs) ?? [];
assert.equal(urls.length, LOCALES.length, "one sitemap entry per locale");
assert.ok(read("llms.txt").includes(localeUrl("en")), "llms.txt");

const header = read("_headers").match(
  /^\s*Content-Security-Policy:\s*(.+)$/im,
)?.[1];
assert.ok(header, "deployed Content-Security-Policy");
const policy = new Map(
  header.split(";").map((part) => {
    const [name, ...values] = part.trim().split(/\s+/);
    return [name, values];
  }),
);
for (const [directive, source] of [
  ["default-src", "'none'"],
  ["script-src", "'self'"],
  ["style-src", "'self'"],
  ["img-src", "'self'"],
  ["font-src", "'self'"],
]) {
  assert.deepEqual(policy.get(directive), [source], directive);
}

function localAsset(value, context) {
  assert.match(value, /^\/(?!\/)/, `${context}: same-origin asset path`);
  const pathname = new URL(value, localeUrl("en")).pathname;
  assert.ok(read(pathname.slice(1)).length, `${context}: emitted asset`);
}

function assertCsp(elements, context) {
  for (const [tag, attrs] of elements) {
    assert.notEqual(tag, "style", `${context}: inline stylesheet`);
    assert.ok(
      !Object.hasOwn(attrs, "style"),
      `${context}: inline style attribute`,
    );
    assert.ok(
      !Object.keys(attrs).some((key) => /^on[a-z]+$/.test(key)),
      `${context}: inline event handler`,
    );
    for (const value of [attrs.href, attrs.src, attrs["xlink:href"]]) {
      assert.doesNotMatch(
        value ?? "",
        /^\s*(?:data|javascript):/i,
        `${context}: active/data URL`,
      );
    }
  }
}

const cloudRuntimeIcons = ["/runtimes/anthropic.svg", "/runtimes/openai.svg"];
for (const icon of cloudRuntimeIcons)
  assertCsp(tags(read(icon.slice(1))), icon);

for (const code of LOCALES) {
  const { htmlLang, dir, ogLocale, prefix } = localeMeta(code);
  const html = read(`${prefix.slice(1)}index.html`);
  const elements = tags(html);
  const inTag = (element) =>
    elements.filter(([name]) => name === element).map(([, attrs]) => attrs);
  const [document] = inTag("html");
  assert.equal(document?.lang, htmlLang, code);
  assert.equal(document.dir, dir, code);
  assert.equal(document["data-theme"], "light", code);
  const links = inTag("link");
  assert.deepEqual(
    links.filter(({ rel }) => rel === "canonical").map(({ href }) => href),
    [localeUrl(code)],
    code,
  );
  const meta = new Map(
    inTag("meta").map((attrs) => [attrs.property ?? attrs.name, attrs.content]),
  );
  assert.equal(meta.get("og:locale"), ogLocale, code);
  assert.equal(meta.get("og:image:type"), "image/png", code);
  assert.equal(meta.get("twitter:site"), "@owlspace_app", code);
  const image = new URL(meta.get("og:image"));
  assert.equal(image.origin, new URL(localeUrl(code)).origin, code);
  assert.equal(
    image.pathname,
    code === "zh" ? "/og-image-zh.png" : "/og-image.png",
    code,
  );
  localAsset(image.pathname, code);
  for (const [rel, href] of [
    ["apple-touch-icon", "/apple-touch-icon.png"],
    ["icon", "/favicon-192.png"],
  ]) {
    assert.ok(
      links.some((link) => link.rel === rel && link.href === href),
      `${code}: ${rel}`,
    );
    localAsset(href, code);
  }

  assertCsp(elements, code);
  const scripts = [
    ...html.matchAll(/<script\b([^>]*)>([\s\S]*?)<\/script\s*>/gi),
  ].map(([, attrs, body]) => [attributes(attrs), body]);
  const structuredData = [];
  for (const [script, body] of scripts) {
    if (script.type === "application/ld+json" && !script.src) {
      structuredData.push(...JSON.parse(body)["@graph"]);
    } else {
      assert.ok(
        script.src && !body.trim(),
        `${code}: executable script must be external`,
      );
      localAsset(script.src, code);
    }
  }
  assert.ok(
    structuredData.some(
      (item) => item["@type"] === "FAQPage" && item.inLanguage === htmlLang,
    ),
    `${code}: localized FAQ metadata`,
  );
  assert.ok(
    scripts.some(([script]) => script.src === "/theme-init.js"),
    code,
  );
  assert.equal(
    scripts.some(([script]) => script.src === "/locale-init.js"),
    code === "en",
    code,
  );
  assert.ok(
    scripts.some(
      ([script]) =>
        script.type === "module" && script.src?.startsWith("/_astro/"),
    ),
    `${code}: application module`,
  );
  for (const link of links.filter(({ rel }) => rel === "stylesheet"))
    localAsset(link.href, code);
  for (const icon of cloudRuntimeIcons)
    assert.ok(
      inTag("img").some(({ src }) => src === icon),
      `${code}: ${icon}`,
    );

  const footer = html.match(/<footer\b[^>]*>([\s\S]*?)<\/footer>/i)?.[1];
  assert.ok(footer, `${code}: footer`);
  const footerLinks = new Set(tags(footer, "a").map(([, { href }]) => href));
  for (const href of [
    prefix,
    "https://owlfoundry.org",
    "https://github.com/owlfoundry/owlspace",
    "https://discord.gg/b2B6SgHyxb",
    "https://x.com/owlspace_app",
    "https://github.com/owlfoundry/owlspace/tree/main/spec",
    "mailto:hello@owlspace.app",
  ])
    assert.ok(footerLinks.has(href), `${code}: footer link ${href}`);

  const languageList = [
    ...html.matchAll(/<ul\b([^>]*)>([\s\S]*?)<\/ul>/gi),
  ].find(([, attrs]) => attributes(attrs).id === "header-languages")?.[2];
  assert.ok(languageList, `${code}: header language list`);
  const languageLinks = new Set(
    tags(languageList, "a").map(([, { href }]) => href),
  );
  for (const locale of LOCALES)
    assert.ok(
      languageLinks.has(localeMeta(locale).prefix),
      `${code}: header link for ${locale}`,
    );
  const ids = new Set(elements.map(([, { id }]) => id));
  assert.ok(ids.has("faq"), `${code}: FAQ fragment target`);
  const anchors = inTag("a");
  const campaignCard = "story-campaign-card";
  assert.ok(ids.has(campaignCard), `${code}: campaign Card fragment target`);
  assert.ok(
    anchors.filter(({ href }) => href === `#${campaignCard}`).length >= 2,
    `${code}: both workflow stories link to the campaign Card`,
  );
  for (const { href } of anchors) {
    if (href?.startsWith("#") && href.length > 1)
      assert.ok(
        ids.has(decodeURIComponent(href.slice(1))),
        `${code}: broken fragment ${href}`,
      );
  }

  const entries = urls.filter(
    (url) => url.match(/<loc>([^<]+)<\/loc>/)?.[1] === localeUrl(code),
  );
  assert.equal(entries.length, 1, `${code}: sitemap entry`);
  const sitemapLinks = tags(entries[0], "xhtml:link").map(([, attrs]) => attrs);
  const alternates = [
    ...LOCALES.map((locale) => [
      localeMeta(locale).hreflang,
      localeUrl(locale),
    ]),
    ["x-default", localeUrl("en")],
  ];
  for (const [lang, href] of alternates) {
    for (const alternateLinks of [links, sitemapLinks]) {
      assert.ok(
        alternateLinks.some(
          (link) =>
            link.rel === "alternate" &&
            link.hreflang === lang &&
            link.href === href,
        ),
        `${code}: ${lang} alternate`,
      );
    }
  }
}

console.log(
  `Verified ${LOCALES.length} locale pages, sitemap, and CSP-compatible assets.`,
);
