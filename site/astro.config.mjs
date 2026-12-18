import { execFileSync } from "node:child_process";
import { URL } from "node:url";
import { satteri } from "@astrojs/markdown-satteri";
import react from "@astrojs/react";
import sitemap from "@astrojs/sitemap";
import tailwindcss from "@tailwindcss/vite";
import { defineConfig } from "astro/config";
import {
  GUIDE_LOCALES,
  GUIDE_SLUGS,
  guideAlternates,
  guidePath,
} from "./src/guides/routes.ts";
import { LOCALES, localeMeta } from "./src/i18n/schema.ts";

function resolveContentLastMod() {
  try {
    const iso = execFileSync(
      "git",
      ["log", "-1", "--format=%cI", "--", "src"],
      {
        encoding: "utf8",
        stdio: ["ignore", "pipe", "ignore"],
      },
    ).trim();
    return iso ? new Date(iso).toISOString() : undefined;
  } catch {
    return undefined;
  }
}

const scrollGuideTables = {
  name: "scroll-guide-tables",
  element: {
    filter: ["table"],
    visit(table, ctx) {
      const label = ctx.data.astro?.frontmatter?.tableLabel;
      if (!label) return;
      ctx.wrapNode(table, {
        type: "element",
        tagName: "div",
        properties: {
          className: ["guide-table-scroll"],
          role: "region",
          ariaLabel: label,
          tabIndex: 0,
        },
        children: [],
      });
    },
  },
};

const contentLastMod = resolveContentLastMod();
const guideSlugsByPath = new Map(
  GUIDE_LOCALES.flatMap((locale) =>
    GUIDE_SLUGS.map((slug) => [guidePath(locale, slug), slug]),
  ),
);

export default defineConfig({
  site: "https://owlspace.app",
  output: "static",
  build: {
    inlineStylesheets: "never",
  },
  i18n: {
    defaultLocale: "en",
    locales: [...LOCALES],
    routing: {
      prefixDefaultLocale: false,
    },
  },
  markdown: {
    syntaxHighlight: false,
    processor: satteri({ hastPlugins: [scrollGuideTables] }),
  },
  vite: {
    plugins: [tailwindcss()],
    build: {
      assetsInlineLimit: 0,
    },
  },
  integrations: [
    react(),
    sitemap({
      i18n: {
        defaultLocale: "en",
        locales: Object.fromEntries(
          LOCALES.map((code) => [code, localeMeta(code).hreflang]),
        ),
      },
      namespaces: {
        news: false,
        image: false,
        video: false,
        xhtml: true,
      },
      filter: (page) => !page.endsWith("/404/"),
      serialize(item) {
        const slug = guideSlugsByPath.get(new URL(item.url).pathname);
        if (slug) {
          item.links = guideAlternates(slug).map(({ lang, url }) => ({
            lang,
            url,
          }));
        }
        if (item.links && item.links.length > 0) {
          const defaultLink = item.links.find((link) => link.lang === "en");
          if (
            defaultLink &&
            !item.links.some((link) => link.lang === "x-default")
          ) {
            item.links.push({
              lang: "x-default",
              url: defaultLink.url,
            });
          }
        }
        if (contentLastMod && !item.lastmod) {
          item.lastmod = contentLastMod;
        }
        return item;
      },
    }),
  ],
});
