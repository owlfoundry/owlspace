import { execFileSync } from "node:child_process";
import react from "@astrojs/react";
import sitemap from "@astrojs/sitemap";
import tailwindcss from "@tailwindcss/vite";
import { defineConfig } from "astro/config";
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

const contentLastMod = resolveContentLastMod();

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
