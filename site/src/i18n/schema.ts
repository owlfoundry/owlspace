export const LOCALES = [
  "en",
  "zh",
  "zh-tw",
  "ja",
  "ko",
  "es",
  "pt-br",
  "fr",
  "de",
  "ar",
] as const;
export type Locale = (typeof LOCALES)[number];

interface LocaleDetails {
  htmlLang: string;
  hreflang: string;
  ogLocale: string;
  nativeLabel: string;
  shortLabel: string;
  dir?: "ltr" | "rtl";
}

export type LocaleMeta = Required<LocaleDetails> & { prefix: string };

const details: Record<Locale, LocaleDetails> = {
  en: {
    htmlLang: "en",
    hreflang: "en",
    ogLocale: "en_US",
    nativeLabel: "English",
    shortLabel: "EN",
  },
  zh: {
    htmlLang: "zh-CN",
    hreflang: "zh-Hans",
    ogLocale: "zh_CN",
    nativeLabel: "简体中文",
    shortLabel: "简体",
  },
  "zh-tw": {
    htmlLang: "zh-TW",
    hreflang: "zh-Hant",
    ogLocale: "zh_TW",
    nativeLabel: "繁體中文",
    shortLabel: "繁體",
  },
  ja: {
    htmlLang: "ja",
    hreflang: "ja",
    ogLocale: "ja_JP",
    nativeLabel: "日本語",
    shortLabel: "JA",
  },
  ko: {
    htmlLang: "ko",
    hreflang: "ko",
    ogLocale: "ko_KR",
    nativeLabel: "한국어",
    shortLabel: "KO",
  },
  es: {
    htmlLang: "es",
    hreflang: "es",
    ogLocale: "es_ES",
    nativeLabel: "Español",
    shortLabel: "ES",
  },
  "pt-br": {
    htmlLang: "pt-BR",
    hreflang: "pt-BR",
    ogLocale: "pt_BR",
    nativeLabel: "Português (Brasil)",
    shortLabel: "PT-BR",
  },
  fr: {
    htmlLang: "fr",
    hreflang: "fr",
    ogLocale: "fr_FR",
    nativeLabel: "Français",
    shortLabel: "FR",
  },
  de: {
    htmlLang: "de",
    hreflang: "de",
    ogLocale: "de_DE",
    nativeLabel: "Deutsch",
    shortLabel: "DE",
  },
  ar: {
    htmlLang: "ar",
    hreflang: "ar",
    ogLocale: "ar_AR",
    nativeLabel: "العربية",
    shortLabel: "العربية",
    dir: "rtl",
  },
};

export function localeMeta(locale: Locale): LocaleMeta {
  const entry = details[locale];
  return {
    ...entry,
    dir: entry.dir ?? "ltr",
    prefix: locale === "en" ? "/" : `/${locale}/`,
  };
}

export function localeUrl(
  locale: Locale,
  origin = "https://owlspace.app",
): string {
  const prefix = localeMeta(locale).prefix;
  return new URL(prefix, origin).toString();
}

export type DemoCardKey =
  | "report"
  | "outreach"
  | "research"
  | "release"
  | "campaign"
  | "interviews"
  | "planning"
  | "metrics";
export type DemoColumn = "ready" | "active" | "blocked" | "done";

type Story = { label: string; title: string; text: string };
type Titled = { title: string; text: string };

export interface SiteCopy {
  meta: { title: string; description: string; ogAlt: string };
  nav: {
    workflow: string;
    architecture: string;
    deploy: string;
    language: string;
    theme: string;
    skip: string;
  };
  hero: {
    title: string;
    text: string;
    github: string;
    spec: string;
    availability: string;
  };
  demo: {
    people: { maya: string; nora: string; leo: string };
    name: string;
    workspace: string;
    boards: string;
    board: string;
    otherBoard: string;
    inbox: string;
    fleet: string;
    files: string;
    preview: string;
    hint: string;
    reset: string;
    resetMessage: string;
    columns: Record<DemoColumn, string>;
    cards: Record<DemoCardKey, Titled>;
    kind: { human: string; agent: string };
    agent: { ready: string; running: string; offline: string };
    details: string;
    owner: string;
    dependency: string;
    machine: string;
    file: string;
    gate: {
      label: string;
      cue: string;
      question: string;
      approve: string;
      approved: string;
      pickedUp: string;
      empty: string;
    };
  };
  runtimes: string;
  stories: {
    assign: Story;
    gate: Story & { demoLink: string };
    dependencies: Story & { waitsFor: string };
    fleet: Story & {
      online: string;
      offline: string;
      locations: [string, string, string];
    };
    files: Story & { version: string; pinned: string };
  };
  extras: {
    title: string;
    privacy: Titled;
    pwa: Titled;
    mcp: Titled;
    keyboard: Titled;
  };
  cli: Story & { sample: string; copy: string; copied: string; failed: string };
  architecture: {
    title: string;
    text: string;
    endpoints: [string, string];
    gateway: Titled;
    core: Titled;
    data: [string, string];
    storage: string;
  };
  deploy: {
    title: string;
    status: string;
    self: Titled;
    cloud: Titled;
    soon: string;
  };
  footer: { by: string; design: string; languages: string; licenses: string };
}
