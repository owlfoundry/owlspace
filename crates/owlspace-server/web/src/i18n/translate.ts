import { en } from "./en.ts";
import { zh } from "./zh.ts";
import type { Locale } from "./locale.ts";

export type Key = keyof typeof en;
type Slots<S extends string> =
  S extends `${string}{${infer Param}}${infer Tail}`
    ? Param | Slots<Tail>
    : never;
export type StaticKey = {
  [K in Key]: Slots<(typeof en)[K]> extends never ? K : never;
}[Key];
export type Translate = <K extends Key>(
  _key: K,
  ..._args: [Slots<(typeof en)[NoInfer<K>]>] extends [never]
    ? []
    : [Record<Slots<(typeof en)[NoInfer<K>]>, string | number>]
) => string;

function format(
  locale: Locale,
  key: Key,
  values?: Record<string, string | number>,
) {
  return (locale === "zh" ? zh[key] : en[key]).replace(
    /\{(\w+)\}/g,
    (match, name: string) => values?.[name]?.toString() ?? match,
  );
}

export function translator(locale: Locale): Translate {
  return (key, ...args) => format(locale, key, args[0]);
}
