import { languageTag, type Locale } from "../i18n/locale.ts";

export function formatBytes(size: number, locale: Locale): string {
  const units = ["B", "KiB", "MiB", "GiB", "TiB", "PiB"];
  let amount = size;
  let unit = 0;
  while (amount >= 1024 && unit < units.length - 1) {
    amount /= 1024;
    unit += 1;
  }
  return `${new Intl.NumberFormat(languageTag(locale), { maximumFractionDigits: unit === 0 ? 0 : 1 }).format(amount)} ${units[unit]}`;
}
