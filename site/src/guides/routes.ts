import { localeMeta, localeUrl, type Locale } from "../i18n/schema.ts";

export const GUIDE_LOCALES = ["en", "ja", "pt-br"] as const;
export type GuideLocale = (typeof GUIDE_LOCALES)[number];

export const GUIDE_SLUGS = [
  "compare",
  "compare/vibe-kanban",
  "compare/conductor",
  "compare/paperclip-and-multica",
  "agents/claude-code",
  "agents/codex",
  "agents/opencode",
  "agents/gemini-cli",
  "agentic-development-environment",
  "remote-mcp",
  "runtime-accounts",
] as const;
export type GuideSlug = (typeof GUIDE_SLUGS)[number];

export const runtimeAccountsLabel = {
  en: "Runtime accounts",
  ja: "実行環境のアカウント",
  "pt-br": "Contas dos agentes",
} satisfies Record<GuideLocale, string>;

export function guideLocale(locale: Locale): GuideLocale {
  return GUIDE_LOCALES.find((code) => code === locale) ?? "en";
}

export function guidePath(locale: GuideLocale, slug: GuideSlug): `/${string}/` {
  return locale === "en" ? `/${slug}/` : `/${locale}/${slug}/`;
}

export function guideAlternates(slug: GuideSlug) {
  return GUIDE_LOCALES.map((locale) => ({
    locale,
    lang: localeMeta(locale).hreflang,
    path: guidePath(locale, slug),
    url: new URL(guidePath(locale, slug), localeUrl("en")).href,
  }));
}
