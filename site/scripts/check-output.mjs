import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import process from "node:process";
import console from "node:console";
import { readdirSync, readFileSync } from "node:fs";
import { fileURLToPath, URL } from "node:url";
import { LOCALES, localeMeta, localeUrl } from "../src/i18n/schema.ts";

const read = (path) =>
  readFileSync(new URL(`../dist/${path}`, import.meta.url), "utf8");

const cloudRuntimeIcons = ["/runtimes/anthropic.svg", "/runtimes/openai.svg"];
const legalPages = [
  ["/privacy/", "Privacy Policy"],
  ["/terms/", "Terms of Service"],
];
const legalPaths = legalPages.map(([path]) => path);
const landingFragments = ["mechanism", "capabilities", "deploy", "faq"];
const sharedCardTarget = "story-campaign-card";
const parsed = JSON.parse(
  execFileSync(
    process.env.PYTHON || "python3",
    [
      fileURLToPath(new URL("parse-output.py", import.meta.url)),
      fileURLToPath(new URL("../dist/", import.meta.url)),
      "sitemap-0.xml",
      ...cloudRuntimeIcons.map((icon) => icon.slice(1)),
      ...LOCALES.map((code) => `${localeMeta(code).prefix.slice(1)}index.html`),
      ...legalPaths.map((path) => `${path.slice(1)}index.html`),
      "404.html",
    ],
    { encoding: "utf8", maxBuffer: 16 * 1024 * 1024 },
  ),
);
const urls = parsed["sitemap-0.xml"];
assert.deepEqual(
  urls.map(({ location }) => location).sort(),
  [
    ...LOCALES.map((code) => localeUrl(code)),
    ...legalPaths.map((path) => new URL(path, localeUrl("en")).href),
  ].sort(),
  "one sitemap entry per locale and legal page",
);
const llms = read("llms.txt");
for (const section of ["", ...landingFragments.map((key) => `#${key}`)]) {
  const href = new URL(section, localeUrl("en")).href;
  assert.ok(
    llms.split("\n").some((line) => line.endsWith(`: ${href}`)),
    `llms.txt: ${href}`,
  );
}
const assets = readdirSync(new URL("../dist/_astro/", import.meta.url));
assert.ok(
  assets.some((file) => /geist.*\.woff2$/i.test(file)),
  "local Geist fonts",
);
assert.ok(
  !assets.some((file) => /newsreader/i.test(file)),
  "no legacy display font assets",
);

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

function assertPageAssets({ elements, scripts }, context) {
  assertCsp(elements, context);
  const structuredData = [];
  for (const [script, body] of scripts) {
    if (script.type === "application/ld+json" && !script.src) {
      structuredData.push(...JSON.parse(body)["@graph"]);
    } else {
      assert.ok(
        script.src && !body.trim(),
        `${context}: executable script must be external`,
      );
      localAsset(script.src, context);
    }
  }
  for (const [tag, attrs] of elements) {
    if (tag === "img") localAsset(attrs.src, context);
    if (
      tag === "link" &&
      ["stylesheet", "icon", "apple-touch-icon"].includes(attrs.rel)
    )
      localAsset(attrs.href, context);
  }
  return structuredData;
}

function assertFragments(anchors, ids, context) {
  for (const { href } of anchors) {
    if (href?.startsWith("#") && href.length > 1)
      assert.ok(
        ids.has(decodeURIComponent(href.slice(1))),
        `${context}: broken fragment ${href}`,
      );
  }
}

for (const icon of cloudRuntimeIcons) assertCsp(parsed[icon.slice(1)], icon);

for (const code of LOCALES) {
  const { htmlLang, dir, ogLocale, prefix } = localeMeta(code);
  const { elements, scripts, footerLinks, languageLinks } =
    parsed[`${prefix.slice(1)}index.html`];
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

  const structuredData = assertPageAssets({ elements, scripts }, code);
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
  for (const icon of cloudRuntimeIcons)
    assert.ok(
      inTag("img").some(({ src }) => src === icon),
      `${code}: ${icon}`,
    );

  assert.ok(footerLinks, `${code}: footer`);
  for (const href of [
    prefix,
    "https://owlfoundry.org",
    "https://github.com/owlfoundry/owlspace",
    "https://discord.gg/b2B6SgHyxb",
    "https://x.com/owlspace_app",
    "https://github.com/owlfoundry/owlspace/tree/main/spec",
    "mailto:hello@owlspace.app",
    ...legalPaths,
  ])
    assert.ok(footerLinks.includes(href), `${code}: footer link ${href}`);

  assert.ok(languageLinks, `${code}: header language list`);
  for (const locale of LOCALES)
    assert.ok(
      languageLinks.includes(localeMeta(locale).prefix),
      `${code}: header link for ${locale}`,
    );
  const ids = elements.map(([, { id }]) => id).filter(Boolean);
  const anchors = inTag("a");
  for (const key of [...landingFragments, sharedCardTarget]) {
    assert.equal(
      ids.filter((id) => id === key).length,
      1,
      `${code}: unique #${key} target`,
    );
    const references = anchors.filter(({ href }) => href === `#${key}`);
    assert.ok(
      references.length >= (key === sharedCardTarget ? 2 : 1),
      `${code}: links to #${key}`,
    );
  }
  assertFragments(anchors, new Set(ids), code);

  const entries = urls.filter(({ location }) => location === localeUrl(code));
  assert.equal(entries.length, 1, `${code}: sitemap entry`);
  const sitemapLinks = entries[0].links;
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

for (const [path, heading] of legalPages) {
  const page = parsed[`${path.slice(1)}index.html`];
  const { elements, scripts, footerLinks, languageLinks } = page;
  const canonical = new URL(path, localeUrl("en")).href;
  const inTag = (element) =>
    elements.filter(([name]) => name === element).map(([, attrs]) => attrs);
  const [document] = inTag("html");
  assert.equal(document?.lang, "en", path);
  assert.equal(document.dir, "ltr", path);
  const links = inTag("link");
  assert.deepEqual(
    links.filter(({ rel }) => rel === "canonical").map(({ href }) => href),
    [canonical],
    path,
  );
  assert.ok(!links.some(({ rel }) => rel === "alternate"), path);
  const meta = new Map(
    inTag("meta").map((attrs) => [attrs.property ?? attrs.name, attrs.content]),
  );
  assert.equal(meta.get("og:url"), canonical, path);
  assert.equal(meta.get("og:title"), `${heading} — OwlSpace`, path);
  assert.ok(meta.get("description"), path);
  assert.equal(meta.get("og:description"), meta.get("description"), path);
  assert.ok(!meta.has("og:locale:alternate") && !meta.has("robots"), path);
  assert.equal(languageLinks, null, `${path}: no language switcher`);
  assert.ok(!scripts.some(([{ src }]) => src === "/locale-init.js"), path);
  assert.ok(
    scripts.some(([{ src }]) => src === "/theme-init.js"),
    path,
  );
  assert.ok(
    scripts.some(
      ([{ type, src }]) => type === "module" && src?.startsWith("/_astro/"),
    ),
    `${path}: theme control module`,
  );
  const graph = assertPageAssets(page, path);
  assert.deepEqual(
    graph.map((item) => item["@type"]),
    ["Organization", "WebSite", "WebPage"],
    path,
  );
  const webPage = graph.find((item) => item["@type"] === "WebPage");
  assert.equal(webPage.url, canonical, path);
  assert.equal(webPage.inLanguage, "en", path);
  for (const href of ["/", ...legalPaths])
    assert.ok(footerLinks?.includes(href), `${path}: footer link ${href}`);

  const ids = new Set(elements.map(([, { id }]) => id));
  const anchors = inTag("a");
  assertFragments(anchors, ids, path);
  for (const { id } of inTag("h2")) {
    assert.ok(
      id && anchors.some(({ href }) => href === `#${id}`),
      `${path}: TOC link for ${id}`,
    );
  }
  assert.deepEqual(
    urls.find(({ location }) => location === canonical).links,
    [],
    `${path}: no sitemap alternates`,
  );
}

const notFound = parsed["404.html"];
assertPageAssets(notFound, "404");
assert.ok(
  notFound.elements.some(
    ([tag, attrs]) =>
      tag === "meta" &&
      attrs.name === "robots" &&
      attrs.content === "noindex, nofollow",
  ),
  "404: noindex",
);
assert.ok(
  !notFound.scripts.some(([{ src }]) => src === "/locale-init.js"),
  "404: no locale redirect",
);

console.log(
  `Verified ${LOCALES.length} locale pages, ${legalPages.length} legal pages, 404, sitemap, llms.txt, and CSP-compatible assets.`,
);
