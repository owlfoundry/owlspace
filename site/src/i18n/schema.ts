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
  "release" | "polish" | "feedback" | "onboarding" | "brand";
export type DemoColumn = "ready" | "active" | "blocked" | "done";

type Story = { label: string; title: string; text: string };
type Titled = { title: string; text: string };

export interface SiteCopy {
  meta: { title: string; description: string; ogAlt: string };
  nav: {
    workflow: string;
    capabilities: string;
    faq: string;
    deploy: string;
    language: string;
    theme: string;
    skip: string;
    cta: string;
  };
  hero: {
    title: string;
    text: string;
    github: string;
    explore: string;
    spec: string;
    availability: string;
    trust: [string, string];
  };
  demo: {
    labels: Record<DemoCardKey, string>;
    priority: Record<"low" | "medium" | "high" | "urgent", string>;
    subcards: string;
    people: { maya: string; nora: string; leo: string };
    name: string;
    workspace: string;
    boards: string;
    board: string;
    otherBoard: string;
    channels: string;
    dms: string;
    inbox: string;
    files: string;
    automation: string;
    fleet: string;
    reset: string;
    resetMessage: string;
    preview: {
      scenario: string;
      hint: [string, string, string];
      actionChain: string;
      start: string;
      beats: [string, string, string];
      playing: string;
      interactive: string;
      pause: string;
      resume: string;
      unlocked: string;
      pinned: string;
      finish: string;
      assign: string;
      assigned: string;
      polishAssigned: string;
      resumed: string;
      feedbackHandoff: string;
      releaseUnlocked: string;
    };
    inboxView: {
      categories: {
        action: string;
        mention: string;
        update: string;
        system: string;
      };
      markDone: string;
      restore: string;
      empty: string;
      items: {
        actionReady: string;
        updateWorking: string;
        updateDone: string;
        channelMention: string;
        dmReply: string;
        systemGuard: string;
      };
    };
    channelView: {
      topic: string;
      composerHint: string;
      messages: [string, string, string];
    };
    dmView: {
      you: string;
      newContext: string;
      composerHint: string;
      messages: [string, string];
    };
    runtimeDock: {
      label: string;
      logs: Record<
        | "ready"
        | "drafting"
        | "waiting"
        | "revising"
        | "polish"
        | "reviewing"
        | "writing"
        | "handoff",
        [string, string]
      >;
    };
    columns: Record<DemoColumn, string>;
    cards: Record<DemoCardKey, Titled>;
    agent: Record<"ready" | "running" | "offline", string>;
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
  runtimeMore: string;
  mechanism: {
    title: string;
    steps: [Titled, Titled, Titled, Titled];
    board: string;
    engine: string;
    steering: string;
    retained: string;
    packet: string;
    context: [string, string, string, string, string];
    releaseRules: string;
    parallel: string;
    scheduled: string;
    stopped: string;
    notified: string;
  };
  story: {
    views: Titled & {
      label: string;
      filters: [string, string, string];
      subtasks: [string, string, string];
      archive: string;
    };
    channels: Story & { builderReply: string };
    inbox: Story;
  };
  cli: Titled & {
    steps: [Titled, Titled, Titled];
    guide: string;
  };
  deploy: {
    title: string;
    text: string;
    workspace: string;
    connections: [Titled, Titled, Titled];
    trust: [string, string, string, string];
    self: Titled;
    cloud: Titled;
    cloudBadge: string;
    openBadge: string;
    cloudCta: string;
  };
  faq: {
    eyebrow: string;
    title: string;
    text: string;
    items: ReadonlyArray<{ question: string; answer: string }>;
  };
  footer: {
    tagline: string;
    productHeading: string;
    guidesHeading: string;
    openSourceHeading: string;
    legalHeading: string;
    compare: string;
    remoteMcp: string;
    runtimeAccounts: string;
    releases: string;
    security: string;
    license: string;
    privacy: string;
    terms: string;
    about: string;
    contact: string;
    support: string;
    licenseNote: string;
  };
  finale: Titled;
}
