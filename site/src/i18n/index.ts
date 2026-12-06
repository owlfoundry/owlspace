import { en } from "./en";
import { es } from "./es";
import { ja } from "./ja";
import { ptBr } from "./pt-br";
import type { Locale, SiteCopy } from "./schema";
import { zh } from "./zh";

export { LOCALE_META, LOCALES, localeUrl } from "./schema";
export type { DemoCardCopy, Locale, LocaleMeta, SiteCopy } from "./schema";

const DICTIONARIES: Record<Locale, SiteCopy> = {
  en,
  zh,
  ja,
  "pt-br": ptBr,
  es,
};

export function getCopy(locale: Locale): SiteCopy {
  return DICTIONARIES[locale];
}
