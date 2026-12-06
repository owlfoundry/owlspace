export const LOCALES = ["en", "zh", "ja", "pt-br", "es"] as const;
export type Locale = (typeof LOCALES)[number];

export interface LocaleMeta {
  code: Locale;
  htmlLang: string;
  hreflang: string;
  ogLocale: string;
  nativeLabel: string;
  shortLabel: string;
  prefix: string;
}

export const LOCALE_META: Record<Locale, LocaleMeta> = {
  en: {
    code: "en",
    htmlLang: "en",
    hreflang: "en",
    ogLocale: "en_US",
    nativeLabel: "English",
    shortLabel: "EN",
    prefix: "/",
  },
  zh: {
    code: "zh",
    htmlLang: "zh-CN",
    hreflang: "zh-Hans",
    ogLocale: "zh_CN",
    nativeLabel: "简体中文",
    shortLabel: "中文",
    prefix: "/zh/",
  },
  ja: {
    code: "ja",
    htmlLang: "ja",
    hreflang: "ja",
    ogLocale: "ja_JP",
    nativeLabel: "日本語",
    shortLabel: "日本語",
    prefix: "/ja/",
  },
  "pt-br": {
    code: "pt-br",
    htmlLang: "pt-BR",
    hreflang: "pt-BR",
    ogLocale: "pt_BR",
    nativeLabel: "Português (BR)",
    shortLabel: "PT-BR",
    prefix: "/pt-br/",
  },
  es: {
    code: "es",
    htmlLang: "es",
    hreflang: "es",
    ogLocale: "es_ES",
    nativeLabel: "Español",
    shortLabel: "ES",
    prefix: "/es/",
  },
};

export function localeUrl(
  locale: Locale,
  origin = "https://owlspace.app",
): string {
  const prefix = LOCALE_META[locale].prefix;
  return new URL(prefix, origin).toString();
}

export interface DemoCardCopy {
  id: string;
  title: string;
  owner: string;
  ownerKind: "human" | "agent";
  runtime?: string;
  machine?: string;
  dependencyLabel?: string;
  artifact?: string;
  handoff: string;
  gatePrompt?: string;
}

export interface SiteCopy {
  meta: {
    title: string;
    description: string;
    ogAlt: string;
  };
  nav: {
    features: string;
    workflow: string;
    cli: string;
    architecture: string;
    deploy: string;
    github: string;
    spec: string;
    themeToggle: string;
    languageLabel: string;
  };
  hero: {
    badge: string;
    headlineLine1: string;
    headlineLine2: string;
    subheadline: string;
    ctaPrimary: string;
    ctaSecondary: string;
    metaStrip: string[];
  };
  demo: {
    workspacePath: string;
    tabBoard: string;
    tabFleet: string;
    tabFallback: string;
    hintText: string;
    resetButton: string;
    columns: {
      ready: string;
      active: string;
      blocked: string;
      done: string;
    };
    gateBannerTitle: string;
    gateApproveAction: string;
    gateResolvedLog: string;
    agentWokeLog: string;
    inspectorTitle: string;
    ownerLabel: string;
    machineLabel: string;
    artifactLabel: string;
    handoffLabel: string;
    activityLabel: string;
    cards: {
      donePrereq: DemoCardCopy;
      activeBuild: DemoCardCopy;
      blockedGate: DemoCardCopy;
      readyNext: DemoCardCopy;
    };
    fleetMachines: {
      name: string;
      kind: string;
      status: string;
      latency: string;
      agents: string;
      workspaces: string;
    }[];
    fallbackTitle: string;
    fallbackSubtitle: string;
    fallbackSteps: {
      rank: string;
      name: string;
      role: string;
      status: string;
      note: string;
    }[];
  };
  pillars: {
    eyebrow: string;
    heading: string;
    subheading: string;
    items: {
      tag: string;
      title: string;
      description: string;
      highlights: string[];
    }[];
  };
  cli: {
    eyebrow: string;
    heading: string;
    subheading: string;
    copyLabel: string;
    copiedLabel: string;
    tabs: {
      id: string;
      label: string;
      caption: string;
      commands: string[];
    }[];
  };
  architecture: {
    eyebrow: string;
    heading: string;
    subheading: string;
    layers: {
      label: string;
      title: string;
      detail: string;
    }[];
    invariants: {
      title: string;
      description: string;
    }[];
  };
  deploy: {
    eyebrow: string;
    heading: string;
    subheading: string;
    selfHost: {
      badge: string;
      title: string;
      description: string;
      points: string[];
      ctaPrimary: string;
      ctaSecondary: string;
    };
    cloud: {
      badge: string;
      title: string;
      description: string;
      points: string[];
      statusNote: string;
      ctaPrimary: string;
    };
  };
  footer: {
    tagline: string;
    productTitle: string;
    ecosystemTitle: string;
    languagesTitle: string;
    licenseNote: string;
  };
}
