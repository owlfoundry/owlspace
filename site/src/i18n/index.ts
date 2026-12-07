import { ar } from "./ar";
import { de } from "./de";
import { en } from "./en";
import { es } from "./es";
import { fr } from "./fr";
import { ja } from "./ja";
import { ko } from "./ko";
import { ptBr } from "./pt-br";
import type { Locale, SiteCopy } from "./schema";
import { zh } from "./zh";
import { zhTw } from "./zh-tw";

export { LOCALES, localeMeta, localeUrl } from "./schema";
export type { Locale, SiteCopy } from "./schema";

const dictionaries: Record<Locale, SiteCopy> = {
  en,
  zh,
  "zh-tw": zhTw,
  ja,
  ko,
  es,
  "pt-br": ptBr,
  fr,
  de,
  ar,
};

export function getCopy(locale: Locale): SiteCopy {
  return dictionaries[locale];
}
