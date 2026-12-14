export type Locale = "en" | "zh";
export type LocalePreference = Locale | "system";

export function resolveLocale(languages: readonly string[]): Locale {
  for (const language of languages) {
    const tag = language.toLowerCase();
    if (tag === "en" || tag.startsWith("en-")) return "en";
    if (tag === "zh" || /^zh-(?:hans|cn|sg)(?:-|$)/.test(tag)) return "zh";
  }
  return "en";
}

export const languageTag = (locale: Locale) =>
  locale === "zh" ? "zh-Hans" : "en";

export function formatDate(
  locale: Locale,
  value: string,
  options?: Intl.DateTimeFormatOptions,
) {
  return new Intl.DateTimeFormat(
    languageTag(locale),
    options ?? { dateStyle: "medium", timeStyle: "short" },
  ).format(new Date(value));
}
