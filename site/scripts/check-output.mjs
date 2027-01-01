import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import process from "node:process";
import console from "node:console";
import { readdirSync, readFileSync, statSync } from "node:fs";
import { fileURLToPath, URL } from "node:url";
import { runInNewContext } from "node:vm";
import {
  GUIDE_LOCALES,
  GUIDE_SLUGS,
  guideLocale,
  guidePath,
} from "../src/guides/routes.ts";
import { LOCALES, localeMeta, localeUrl } from "../src/i18n/schema.ts";

const read = (path) =>
  readFileSync(new URL(`../dist/${path}`, import.meta.url), "utf8");

const cloudRuntimeIcons = ["/runtimes/anthropic.svg", "/runtimes/openai.svg"];
const glamaConnectorBadge = "/glama-mcp-connector.svg";
const legalPages = [
  ["/privacy/", "Privacy Policy"],
  ["/terms/", "Terms of Service"],
];
const legalPaths = legalPages.map(([path]) => path);
const guidePages = GUIDE_LOCALES.flatMap((locale) =>
  GUIDE_SLUGS.map((slug) => ({ locale, slug, path: guidePath(locale, slug) })),
);
const origin = localeUrl("en");
const pageFile = (path) => `${path.slice(1)}index.html`;
const sitePaths = [
  ...LOCALES.map((locale) => localeMeta(locale).prefix),
  ...legalPaths,
  ...guidePages.map(({ path }) => path),
];
const dist = new URL("../dist/", import.meta.url);
for (const [publicPath, brandPath] of [
  ["favicon.svg", "owlspace-icon.svg"],
  ["favicon-192.png", "owlspace-icon-192.png"],
  ["favicon.ico", "favicon.ico"],
  ["apple-touch-icon.png", "owlspace-apple-touch-180.png"],
]) {
  assert.deepEqual(
    readFileSync(new URL(publicPath, dist)),
    readFileSync(new URL(`brand/${brandPath}`, dist)),
    `${publicPath}: matches the canonical brand kit`,
  );
}
for (const path of ["og-image.png", "og-image-zh.png"]) {
  const png = readFileSync(new URL(path, dist));
  assert.equal(png.subarray(0, 8).toString("hex"), "89504e470d0a1a0a", path);
  assert.deepEqual(
    [png.readUInt32BE(16), png.readUInt32BE(20)],
    [1200, 630],
    path,
  );
}
const themeInit = read("theme-init.js");
const guidePrompt = read("guide-prompt.js");
const tokens = readFileSync(
  new URL("../src/styles/tokens.css", import.meta.url),
  "utf8",
);
const themeCanvas = (theme) =>
  tokens
    .split(`color-scheme: ${theme};`)[1]
    .match(/--owl-canvas: (#[\da-f]{6});/)[1];
const htmlFiles = [...sitePaths.map(pageFile), "404.html"];
assert.deepEqual(
  readdirSync(dist, { recursive: true })
    .filter((file) => file.endsWith(".html"))
    .sort(),
  htmlFiles.slice().sort(),
  "exact generated HTML inventory",
);
const landingFragments = ["mechanism", "capabilities", "deploy", "faq"];
const sharedCardTarget = "story-campaign-card";
const parsed = JSON.parse(
  execFileSync(
    process.env.PYTHON || "python3",
    [
      fileURLToPath(new URL("parse-output.py", import.meta.url)),
      fileURLToPath(dist),
      "sitemap-index.xml",
      "sitemap-0.xml",
      ...[...cloudRuntimeIcons, glamaConnectorBadge].map((asset) =>
        asset.slice(1),
      ),
      ...htmlFiles,
    ],
    { encoding: "utf8", maxBuffer: 16 * 1024 * 1024 },
  ),
);
assert.deepEqual(
  parsed["sitemap-index.xml"],
  [new URL("sitemap-0.xml", origin).href],
  "every advertised sitemap is verified",
);
const urls = parsed["sitemap-0.xml"];
assert.doesNotMatch(
  read("sitemap-0.xml"),
  /<lastmod>/,
  "no fabricated page timestamps",
);
assert.deepEqual(
  urls.map(({ location }) => location).sort(),
  sitePaths.map((path) => new URL(path, origin).href).sort(),
  "exact sitemap entries for landing, legal, and guide pages",
);
const llms = read("llms.txt");
for (const section of [
  "",
  ...landingFragments.map((key) => `#${key}`),
  ...GUIDE_SLUGS.map((slug) => guidePath("en", slug)),
]) {
  const href = new URL(section, origin).href;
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
  ["connect-src", "'self'"],
  ["manifest-src", "'self'"],
]) {
  assert.deepEqual(policy.get(directive), [source], directive);
}

function localAsset(value, context) {
  assert.match(value, /^\/(?!\/)/, `${context}: same-origin asset path`);
  const url = new URL(value, origin);
  assert.equal(url.origin, new URL(origin).origin, context);
  const { pathname } = url;
  assert.ok(
    statSync(new URL(`../dist${pathname}`, import.meta.url)).isFile(),
    `${context}: emitted asset ${value}`,
  );
}

for (const css of assets.filter((file) => file.endsWith(".css"))) {
  const content = read(`_astro/${css}`);
  assert.doesNotMatch(content, /@import\s/i, `${css}: bundled styles only`);
  for (const [, ref] of content.matchAll(
    /url\(\s*["']?([^"')\s]+)["']?\s*\)/gi,
  )) {
    if (!ref.startsWith("#")) localAsset(ref, css);
  }
}

const assetLinks = new Set([
  "stylesheet",
  "icon",
  "apple-touch-icon",
  "preload",
  "modulepreload",
  "manifest",
  "preconnect",
  "dns-prefetch",
  "prefetch",
  "prerender",
]);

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
    for (const name of ["ping", "srcdoc"]) {
      assert.ok(!Object.hasOwn(attrs, name), `${context}: no ${name}`);
    }
    for (const name of [
      "href",
      "src",
      "xlink:href",
      "poster",
      "data",
      "action",
      "formaction",
    ]) {
      const value = attrs[name];
      if (value) {
        const { protocol } = new URL(value, origin);
        assert.ok(
          !["data:", "javascript:"].includes(protocol),
          `${context}: active/data URL`,
        );
      }
    }
  }
}

function assertPageAssets({ elements, scripts }, context) {
  assertCsp(elements, context);
  const structuredData = [];
  for (const [script, body] of scripts) {
    if (script.type === "application/ld+json" && !script.src) {
      const graph = JSON.parse(body);
      assert.equal(graph["@context"], "https://schema.org", context);
      assert.ok(Array.isArray(graph["@graph"]), context);
      structuredData.push(...graph["@graph"]);
    } else {
      assert.ok(
        script.src && !body.trim(),
        `${context}: executable script must be external`,
      );
      localAsset(script.src, context);
    }
  }
  for (const [tag, attrs] of elements) {
    for (const name of ["src", "poster"]) {
      if (attrs[name]) localAsset(attrs[name], context);
    }
    for (const name of ["srcset", "imagesrcset"]) {
      if (attrs[name]) {
        for (const candidate of attrs[name].split(",")) {
          localAsset(candidate.trim().split(/\s+/)[0], context);
        }
      }
    }
    if (
      tag === "link" &&
      attrs.rel?.split(/\s+/).some((rel) => assetLinks.has(rel))
    ) {
      localAsset(attrs.href, context);
    }
  }
  return structuredData;
}

const tags = (page, tag) =>
  page.elements.filter(([name]) => name === tag).map(([, attrs]) => attrs);
const byPath = new Map([
  ...sitePaths.map((path) => [path, parsed[pageFile(path)]]),
  ["/404.html", parsed["404.html"]],
]);
const idsByPath = new Map(
  [...byPath].map(([path, { elements }]) => [
    path,
    new Set(elements.map(([, { id }]) => id).filter(Boolean)),
  ]),
);
for (const [path, page] of byPath) {
  for (const { href } of tags(page, "a")) {
    // The hosted app is served separately from the static marketing build.
    if (
      !href ||
      href === "https://owlspace.app/app/" ||
      href === "https://owlspace.app/app"
    )
      continue;
    const url = new URL(href, new URL(path, origin));
    if (url.origin !== new URL(origin).origin) continue;
    const ids = idsByPath.get(url.pathname);
    assert.ok(ids, `${path}: broken internal link ${href}`);
    if (url.hash) {
      assert.ok(
        ids.has(decodeURIComponent(url.hash.slice(1))),
        `${path}: broken fragment ${href}`,
      );
    }
  }
}

function assertAlternates(path, links, alternates) {
  const canonical = new URL(path, origin).href;
  const expected = [...alternates].sort();
  for (const source of [
    links,
    urls.find(({ location }) => location === canonical).links,
  ]) {
    const actual = source
      .filter(({ rel }) => rel === "alternate")
      .map(({ hreflang, href }) => [hreflang, href]);
    assert.deepEqual(
      actual.sort(),
      expected,
      `${path}: exact alternate cluster`,
    );
  }
}

function assertAgentPrompt(page, path, canonical, expectedVariant = "inline") {
  assert.ok(page.agentPrompt, `${path}: AI prompt box exists`);
  const { value, variant, source, text, links: promptLinks } = page.agentPrompt;
  const bodyText = text.trim();
  const prompt = value.trim();
  const canonicalUrl = new URL(canonical);
  assert.equal(variant, expectedVariant, `${path}: prompt layout variant`);
  assert.ok(bodyText.length > 0, `${path}: visible prompt prose`);
  assert.ok(
    !bodyText.includes(canonical),
    `${path}: visible prompt body keeps canonical URL in card header`,
  );
  assert.equal(
    source.trim(),
    `${canonicalUrl.host}${canonicalUrl.pathname}`,
    `${path}: header displays concise host/path source`,
  );
  assert.equal(
    prompt,
    `${bodyText}\n${canonical}`,
    `${path}: data-agent-prompt-value preserves text plus canonical URL`,
  );
  assert.deepEqual(
    promptLinks.map(({ href }) => {
      const url = new URL(href);
      assert.ok(href.length < 1200, `${path}: keep AI links short`);
      assert.equal(url.searchParams.get("q"), prompt, `${path}: exact prompt`);
      assert.deepEqual(
        [...url.searchParams.keys()],
        url.hostname === "chatgpt.com" ? ["q", "hints"] : ["q"],
        `${path}: only the intended parameters`,
      );
      if (url.hostname === "chatgpt.com") {
        assert.equal(url.searchParams.get("hints"), "search", path);
      }
      return `${url.origin}${url.pathname}`;
    }),
    [
      "https://chatgpt.com/",
      "https://claude.ai/new",
      "https://www.perplexity.ai/search",
    ],
    `${path}: supported AI destinations`,
  );
  for (const { target, rel } of promptLinks) {
    assert.equal(target, "_blank", path);
    assert.deepEqual(rel.split(/\s+/).sort(), ["noopener", "noreferrer"], path);
  }
  assert.equal(
    page.scripts.filter(([{ src }]) => src === "/guide-prompt.js").length,
    1,
    `${path}: external copy script`,
  );
}

function assertFooterGuides(page, locale) {
  const code = guideLocale(locale);
  for (const slug of [
    "compare",
    "agents/claude-code",
    "agents/codex",
    "agents/opencode",
    "agents/gemini-cli",
    "remote-mcp",
    "runtime-accounts",
  ]) {
    const path = guidePath(code, slug);
    assert.ok(page.footerLinks?.includes(path), `${locale}: ${path} in footer`);
    assert.ok(
      tags(page, "a").some(
        ({ href, hreflang }) =>
          href === path && hreflang === localeMeta(code).hreflang,
      ),
      `${locale}: ${path} link language`,
    );
  }
}

function assertThemeChrome(page, path) {
  const [document] = tags(page, "html");
  assert.equal(document["data-theme"], "light", path);
  const chrome = tags(page, "meta").filter(
    ({ name }) => name === "theme-color",
  );
  assert.equal(chrome.length, 1, path);
  assert.equal(chrome[0].content, themeCanvas("light"), path);
  for (const [stored, theme] of [
    [null, "light"],
    ["dark", "dark"],
  ]) {
    const root = { dataset: {} };
    const meta = {
      dataset: { light: chrome[0]["data-light"], dark: chrome[0]["data-dark"] },
    };
    runInNewContext(themeInit, {
      localStorage: { getItem: () => stored },
      document: { documentElement: root, querySelector: () => meta },
    });
    assert.equal(root.dataset.theme, theme, path);
    assert.equal(meta.content, themeCanvas(theme), path);
  }
}

for (const asset of [...cloudRuntimeIcons, glamaConnectorBadge]) {
  assertCsp(parsed[asset.slice(1)], asset);
}

{
  let copiedText = "";
  let shouldFail = false;
  let scheduledReset;
  const label = { textContent: "Copy prompt" };
  const button = {
    hidden: true,
    dataset: { copyLabel: "Copy prompt", copiedLabel: "Prompt copied" },
    querySelector: (sel) => (sel === "[data-agent-copy-label]" ? label : null),
    addEventListener(type, fn) {
      if (type === "click") this.onclick = fn;
    },
  };
  const status = {
    textContent: "",
    dataset: { copied: "Prompt copied.", copyFailed: "Copy failed." },
  };
  const textEl = { textContent: "  Visible body only  " };
  const primaryBox = {
    dataset: {
      agentPromptValue: "Visible body only\nhttps://owlspace.app/zh/",
    },
    querySelector(sel) {
      if (sel === "[data-agent-prompt-text]") return textEl;
      if (sel === "[data-agent-copy]") return button;
      if (sel === "[data-agent-copy-status]") return status;
      return null;
    },
  };
  const fallbackButton = {
    hidden: true,
    dataset: {},
    querySelector: () => null,
    addEventListener(type, fn) {
      if (type === "click") this.onclick = fn;
    },
  };
  const fallbackStatus = {
    textContent: "",
    dataset: { copied: "Copied.", copyFailed: "Failed." },
  };
  const fallbackBox = {
    dataset: {},
    querySelector(sel) {
      if (sel === "[data-agent-prompt-text]")
        return { textContent: "  Fallback prompt\nhttps://owlspace.app/  " };
      if (sel === "[data-agent-copy]") return fallbackButton;
      if (sel === "[data-agent-copy-status]") return fallbackStatus;
      return null;
    },
  };
  runInNewContext(guidePrompt, {
    window: {
      setTimeout: (fn) => {
        scheduledReset = fn;
        return 1;
      },
      clearTimeout: () => {},
    },
    document: { querySelectorAll: () => [primaryBox, fallbackBox] },
    navigator: {
      clipboard: {
        writeText: async (value) => {
          if (shouldFail) throw new Error("denied");
          copiedText = value;
        },
      },
    },
  });
  assert.equal(button.hidden, false);
  await button.onclick();
  assert.equal(copiedText, "Visible body only\nhttps://owlspace.app/zh/");
  assert.equal(button.dataset.copied, "true");
  assert.equal(label.textContent, "Prompt copied");
  assert.equal(status.dataset.state, "copied");
  assert.equal(status.textContent, "Prompt copied.");
  scheduledReset();
  assert.equal(button.dataset.copied, undefined);
  assert.equal(label.textContent, "Copy prompt");

  shouldFail = true;
  await button.onclick();
  assert.equal(button.dataset.copied, undefined);
  assert.equal(status.dataset.state, "failed");
  assert.equal(status.textContent, "Copy failed.");

  shouldFail = false;
  await fallbackButton.onclick();
  assert.equal(copiedText, "Fallback prompt\nhttps://owlspace.app/");
  assert.equal(fallbackStatus.textContent, "Copied.");
}

for (const code of LOCALES) {
  const { htmlLang, dir, ogLocale, prefix } = localeMeta(code);
  const page = byPath.get(prefix);
  const { elements, scripts, footerLinks, languageLinks } = page;
  const inTag = (element) => tags(page, element);
  const [document] = inTag("html");
  assert.equal(document?.lang, htmlLang, code);
  assert.equal(document.dir, dir, code);
  assertThemeChrome(page, prefix);
  assertAgentPrompt(page, prefix, localeUrl(code), "band");
  assert.ok(
    tags(page, "div").some(({ class: cls = "" }) => {
      const names = cls.split(/\s+/);
      return (
        names.includes("wide-shell") && names.includes("home-agent-prompt")
      );
    }),
    `${prefix}: home prompt aligns with wide-shell`,
  );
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
    ["icon", "/favicon.svg"],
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
  const software = structuredData.find(
    (item) => item["@type"] === "SoftwareApplication",
  );
  assert.deepEqual(
    software?.applicationCategory,
    ["BusinessApplication", "DeveloperApplication"],
    code,
  );
  assert.ok(
    !Object.hasOwn(software, "offers"),
    `${code}: OSS has no commercial offer metadata`,
  );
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
  assertFooterGuides(page, code);
  for (const href of [
    prefix,
    `${prefix}#mechanism`,
    `${prefix}#capabilities`,
    `${prefix}#deploy`,
    `${prefix}#faq`,
    "https://owlspace.app/app/",
    "https://owlfoundry.org",
    "https://github.com/owlfoundry/owlspace",
    "https://discord.gg/b2B6SgHyxb",
    "https://x.com/owlspace_app",
    "https://github.com/owlfoundry/owlspace/tree/main/spec",
    "https://github.com/owlfoundry/owlspace/releases",
    "https://github.com/owlfoundry/owlspace/blob/main/SECURITY.md",
    "https://github.com/owlfoundry/owlspace/blob/main/LICENSE",
    "mailto:hello@owlspace.app",
    "mailto:support@owlspace.app",
    ...legalPaths,
  ])
    assert.ok(footerLinks.includes(href), `${code}: footer link ${href}`);
  assert.ok(
    !footerLinks.some((href) => href?.includes("sales@owlspace.app")),
    `${code}: no unconfigured sales mailbox`,
  );
  if (code !== "en") {
    assert.doesNotMatch(
      read(pageFile(prefix)),
      />Runtime accounts</,
      `${code}: localized runtimeAccounts label`,
    );
  }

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
  assertAlternates(prefix, links, [
    ...LOCALES.map((locale) => [
      localeMeta(locale).hreflang,
      localeUrl(locale),
    ]),
    ["x-default", origin],
  ]);
}

for (const { locale, slug, path } of guidePages) {
  const page = byPath.get(path);
  const { htmlLang, dir, ogLocale, prefix } = localeMeta(locale);
  const canonical = new URL(path, origin).href;
  const [document] = tags(page, "html");
  assert.equal(document?.lang, htmlLang, path);
  assert.equal(document.dir, dir, path);
  assertThemeChrome(page, path);
  const links = tags(page, "link");
  assert.deepEqual(
    links.filter(({ rel }) => rel === "canonical").map(({ href }) => href),
    [canonical],
    path,
  );
  const variants = GUIDE_LOCALES.map((code) => ({
    ...localeMeta(code),
    path: guidePath(code, slug),
  }));
  assertAlternates(path, links, [
    ...variants.map(({ hreflang, path }) => [
      hreflang,
      new URL(path, origin).href,
    ]),
    ["x-default", new URL(guidePath("en", slug), origin).href],
  ]);
  assert.deepEqual(
    page.languageLinks?.slice().sort(),
    variants.map(({ path }) => path).sort(),
    `${path}: exact guide language destinations`,
  );
  const metaTags = tags(page, "meta");
  const meta = new Map(
    metaTags.map(({ property, name, content }) => [property ?? name, content]),
  );
  assert.deepEqual(
    metaTags
      .filter(({ property }) => property === "og:locale:alternate")
      .map(({ content }) => content)
      .sort(),
    variants
      .map(({ ogLocale }) => ogLocale)
      .filter((code) => code !== ogLocale)
      .sort(),
    path,
  );
  assert.equal(meta.get("og:type"), "article", path);
  assert.equal(meta.get("og:url"), canonical, path);
  assert.equal(meta.get("og:locale"), ogLocale, path);
  assert.ok(meta.get("description") && !meta.has("robots"), path);
  assert.equal(meta.get("og:description"), meta.get("description"), path);
  assert.equal(
    meta.get("og:image"),
    new URL(locale === "zh" ? "/og-image-zh.png" : "/og-image.png", origin)
      .href,
    path,
  );
  assertFooterGuides(page, locale);
  assert.ok(!page.scripts.some(([{ src }]) => src === "/locale-init.js"), path);
  assert.ok(
    page.scripts.some(([{ src }]) => src === "/theme-init.js"),
    path,
  );
  assert.ok(
    page.scripts.some(
      ([{ type, src }]) => type === "module" && src?.startsWith("/_astro/"),
    ),
    path,
  );

  const graph = assertPageAssets(page, path);
  assert.deepEqual(
    graph.map((item) => item["@type"]),
    ["Organization", "WebSite", "TechArticle", "BreadcrumbList"],
    path,
  );
  const [, , article, breadcrumbs] = graph;
  assert.equal(article.url, canonical, path);
  assert.equal(article.mainEntityOfPage, canonical, path);
  assert.equal(article.inLanguage, htmlLang, path);
  assert.equal(article.headline, meta.get("og:title"), path);
  assert.equal(article.description, meta.get("description"), path);
  assert.equal(article.datePublished, meta.get("article:published_time"), path);
  assert.equal(article.dateModified, meta.get("article:modified_time"), path);
  for (const date of [article.datePublished, article.dateModified]) {
    assert.match(date, /^\d{4}-\d{2}-\d{2}$/, path);
    assert.equal(new Date(date).toISOString().slice(0, 10), date, path);
  }
  assert.ok(article.datePublished <= article.dateModified, path);
  const ancestry = [
    prefix,
    ...(slug.startsWith("compare/") ? [guidePath(locale, "compare")] : []),
    path,
  ];
  assert.deepEqual(
    breadcrumbs.itemListElement.map(({ "@type": type, item, position }) => [
      type,
      item,
      position,
    ]),
    ancestry.map((route, index) => [
      "ListItem",
      new URL(route, origin).href,
      index + 1,
    ]),
    path,
  );
  assert.ok(
    breadcrumbs.itemListElement.every(({ name }) => name),
    path,
  );

  const anchors = tags(page, "a");
  const sections = tags(page, "h2").filter(
    ({ id }) => id !== "guide-cta-title" && id !== "agent-prompt-title",
  );
  assertAgentPrompt(page, path, canonical);
  assert.equal(tags(page, "h1").length, 1, path);
  assert.ok(sections.length > 1, path);
  for (const { id } of sections) {
    assert.ok(
      id && anchors.some(({ href }) => href === `#${id}`),
      `${path}: TOC link for ${id}`,
    );
  }
  if (slug.startsWith("compare") || slug === "runtime-accounts") {
    assert.equal(tags(page, "table").length, 1, path);
    assert.ok(
      tags(page, "div").some(
        (attrs) =>
          attrs.class === "guide-table-scroll" &&
          attrs.role === "region" &&
          attrs["aria-label"] &&
          attrs.tabindex === "0",
      ),
      `${path}: focusable, labeled guide table`,
    );
  }
  if (slug === "runtime-accounts" || slug.startsWith("agents/")) {
    assert.ok(tags(page, "pre").length > 0, `${path}: CLI examples`);
  }
  if (slug.startsWith("agents/")) {
    assert.ok(
      page.articleLinks?.includes(guidePath(locale, "runtime-accounts")),
      `${path}: localized runtime account guide link in article`,
    );
  }
  if (slug === "remote-mcp") {
    assert.ok(
      page.articleLinks?.includes(
        "https://glama.ai/mcp/connectors/io.github.owlfoundry/owlspace",
      ),
      `${path}: direct Glama Connector listing link`,
    );
    assert.ok(
      tags(page, "img").some(
        ({ src, alt }) => src === glamaConnectorBadge && alt,
      ),
      `${path}: local Glama Connector badge with alt text`,
    );
  }
  if (
    [
      "agents/claude-code",
      "agents/codex",
      "agents/gemini-cli",
      "remote-mcp",
    ].includes(slug)
  ) {
    assert.ok(
      page.articleLinks?.includes(
        guidePath(locale, "claude-code-codex-gemini"),
      ),
      `${path}: localized cross-model guide link in article`,
    );
  }
  if (slug === "compare") {
    for (const destination of GUIDE_SLUGS.filter((item) => item !== slug)) {
      assert.ok(
        page.articleLinks?.includes(guidePath(locale, destination)),
        `${path}: ${destination}`,
      );
    }
  }
}

for (const [path, heading] of legalPages) {
  const page = parsed[`${path.slice(1)}index.html`];
  const { scripts, footerLinks, languageLinks } = page;
  const canonical = new URL(path, origin).href;
  const inTag = (element) => tags(page, element);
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

  const anchors = inTag("a");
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
  `Verified ${LOCALES.length} locale pages, ${legalPages.length} legal pages, ${guidePages.length} guide pages, 404, ${urls.length} sitemap URLs and exact alternate clusters, llms.txt, internal links, and CSP-compatible assets.`,
);
