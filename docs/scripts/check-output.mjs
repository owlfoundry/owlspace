import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { glob, readFile } from 'node:fs/promises';
import { fileURLToPath } from 'node:url';
import { JSDOM } from 'jsdom';
import { createMarkdownRenderer } from 'vitepress';

const base = '/docs/';
const origin = 'https://owlspace.app';
const source = new URL('../', import.meta.url);
const dist = new URL('.vitepress/dist/docs/', source);
const read = (file) => readFile(new URL(file, dist), 'utf8');

// Mermaid's strict sanitizer needs a DOM. No scripts or external resources run in this parser.
const { window } = new JSDOM();
globalThis.window = window;
const { default: mermaid } = await import('mermaid');
const parser = new window.DOMParser();
const markdown = await createMarkdownRenderer(fileURLToPath(source));
mermaid.initialize({ startOnLoad: false, securityLevel: 'strict' });

function checkAlternates(links, expected, context) {
  assert.deepEqual(
    [...links].filter((link) => link.getAttribute('rel') === 'alternate')
      .map((link) => [link.getAttribute('hreflang'), link.getAttribute('href')]).sort(),
    Object.entries(expected).sort(),
    `Incorrect hreflang links in ${context}`,
  );
}

const pages = new Map();
let diagrams = 0;
for await (const relative of glob('**/*.md', {
  cwd: fileURLToPath(source),
  exclude: ['.vitepress', 'node_modules', 'public', 'scripts'],
})) {
  const file = relative.replaceAll('\\', '/');
  const route = base + file.replace(/(^|\/)index\.md$/, '$1').replace(/\.md$/, '');
  assert.ok(!pages.has(route), `Duplicate page route: ${route}`);
  pages.set(route, file);

  const tokens = markdown.parse(await readFile(new URL(file, source), 'utf8'), {});
  for (const token of tokens) {
    if (token.type !== 'fence' || token.info.trim().split(/\s+/, 1)[0] !== 'mermaid') continue;
    try {
      await mermaid.parse(token.content);
      diagrams++;
    } catch (cause) {
      throw new Error(`Invalid Mermaid diagram at ${file}:${token.map[0] + 1}`, { cause });
    }
  }
}
assert.ok(pages.has(base), 'Missing documentation home page');
for (const route of pages.keys()) {
  const relative = route.slice(base.length);
  const counterpart = base + (relative.startsWith('zh/') ? relative.slice(3) : `zh/${relative}`);
  assert.ok(pages.has(counterpart), `Missing translated page ${counterpart} for ${route}`);
}

// VitePress reads lastmod from history, which has no entry for new pages before their first commit.
const committed = new Set(execFileSync('git', ['ls-tree', '-rz', '--name-only', 'HEAD', '--', 'docs/'], {
  cwd: new URL('../', source), encoding: 'utf8',
}).split('\0'));
const built = new Map();
const urls = new Set();
const sitemap = parser.parseFromString(await read('sitemap.xml'), 'application/xml');
assert.equal(sitemap.documentElement.localName, 'urlset', 'Invalid sitemap XML');
for (const entry of sitemap.querySelectorAll('url')) {
  const canonical = entry.querySelector('loc')?.textContent;
  assert.ok(canonical?.startsWith(origin + base), `Invalid sitemap URL: ${canonical}`);
  assert.ok(!urls.has(canonical), `Duplicate sitemap entry: ${canonical}`);
  urls.add(canonical);

  const pathname = new URL(canonical).pathname;
  const file = pages.get(pathname);
  assert.ok(file, `Unexpected sitemap route: ${pathname}`);
  if (committed.has(`docs/${file}`)) {
    assert.ok(Number.isFinite(Date.parse(entry.querySelector('lastmod')?.textContent)), `Missing or invalid lastmod for ${canonical}`);
  }
  const isChinese = file.startsWith('zh/');
  const enRoute = pathname.slice(base.length).replace(/^zh\//, '');
  const english = origin + base + enRoute;
  const chinese = `${origin}${base}zh/${enRoute}`;
  const alternates = { 'en-US': english, 'zh-CN': chinese, 'x-default': english };
  checkAlternates(entry.getElementsByTagNameNS('http://www.w3.org/1999/xhtml', 'link'),
    alternates, `sitemap entry for ${canonical}`);

  const document = parser.parseFromString(await read(file.replace(/\.md$/, '.html')), 'text/html');
  assert.equal(document.documentElement.lang, isChinese ? 'zh-CN' : 'en-US', `Wrong HTML language for ${canonical}`);
  built.set(pathname, document);
  assert.deepEqual(
    [...document.head.querySelectorAll('link[rel="canonical"]')].map((link) => link.getAttribute('href')),
    [canonical],
    `Incorrect HTML canonical link for ${canonical}`,
  );
  checkAlternates(document.head.querySelectorAll('link'), alternates, `HTML for ${canonical}`);

  const openGraph = {
    'og:site_name': 'OwlSpace',
    'og:type': enRoute ? 'article' : 'website',
    'og:title': document.title,
    'og:description': document.head.querySelector('meta[name="description"]')?.content,
    'og:url': canonical,
    'og:image': `${origin}/og-image${isChinese ? '-zh' : ''}.png`,
  };
  for (const [property, expected] of Object.entries(openGraph)) {
    assert.ok(expected, `Missing page metadata for ${property} on ${canonical}`);
    assert.deepEqual(
      [...document.head.querySelectorAll(`meta[property="${property}"]`)].map(({ content }) => content),
      [expected],
      `Incorrect ${property} for ${canonical}`,
    );
  }
}
assert.deepEqual(urls, new Set([...pages.keys()].map((route) => origin + route)),
  'The sitemap must contain exactly the paired documentation routes');

const outputFiles = new Set();
for await (const file of glob('**/*.html', { cwd: fileURLToPath(dist) })) {
  outputFiles.add(file.replaceAll('\\', '/'));
}
assert.deepEqual(outputFiles, new Set(['404.html', ...[...pages.values()].map((file) => file.replace(/\.md$/, '.html'))]),
  'Built HTML must match the documentation routes and the 404 page');

for (const [from, document] of built) {
  for (const link of document.querySelectorAll('a[href]')) {
    const href = link.getAttribute('href');
    const target = new URL(href, new URL(from, origin));
    if (target.origin !== origin || !target.pathname.startsWith(base)) continue;
    const route = decodeURIComponent(target.pathname)
      .replace(/(^|\/)index\.html$/, '$1').replace(/\.html$/, '');
    assert.ok(built.has(route), `Broken documentation link on ${from}: ${href}`);
    if (target.hash) {
      assert.ok(built.get(route).getElementById(decodeURIComponent(target.hash.slice(1))),
        `Broken documentation anchor on ${from}: ${href}`);
    }
  }
}
const notFound = parser.parseFromString(await read('404.html'), 'text/html');
assert.equal(notFound.head.querySelector('link[rel="canonical"], link[hreflang], meta[property^="og:"]'), null,
  '404 page must omit canonical, hreflang and Open Graph metadata');
window.close();
console.log(`Verified ${pages.size} bilingual pages, links and anchors, ${diagrams} Mermaid diagrams, sitemap and page metadata`);
