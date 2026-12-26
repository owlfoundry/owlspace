import type { en as EnCatalog } from "./en.ts";
import type { Locale } from "./locale.ts";

export type Key = keyof typeof EnCatalog;
type Catalog = Record<Key, string>;
type Slots<S extends string> =
  S extends `${string}{${infer Param}}${infer Tail}`
    ? Param | Slots<Tail>
    : never;
export type StaticKey = {
  [K in Key]: Slots<(typeof EnCatalog)[K]> extends never ? K : never;
}[Key];
export type Translate = <K extends Key>(
  _key: K,
  ..._args: [Slots<(typeof EnCatalog)[NoInfer<K>]>] extends [never]
    ? []
    : [Record<Slots<(typeof EnCatalog)[NoInfer<K>]>, string | number>]
) => string;

const catalogs: Partial<Record<Locale, Catalog>> = {};
const inflight: Partial<Record<Locale, Promise<Catalog>>> = {};

const loaders: Record<Locale, () => Promise<Catalog>> = {
  en: () => import("./en.ts").then((module) => module.en),
  zh: () => import("./zh.ts").then((module) => module.zh),
};

export function hasCatalog(locale: Locale): boolean {
  return catalogs[locale] !== undefined;
}

export function hasTranslationKey(key: string): key is Key {
  const dictionary = catalogs.en ?? catalogs.zh;
  return dictionary ? Object.hasOwn(dictionary, key) : false;
}

export function defaultTranslation(key: StaticKey): string {
  return (catalogs.en ?? catalogs.zh)?.[key] ?? key;
}

export function ensureCatalog(locale: Locale): Promise<Catalog> {
  const existing = catalogs[locale];
  if (existing) return Promise.resolve(existing);
  let pending = inflight[locale];
  if (!pending) {
    pending = loaders[locale]()
      .then((catalog) => {
        catalogs[locale] = catalog;
        return catalog;
      })
      .finally(() => {
        delete inflight[locale];
      });
    inflight[locale] = pending;
  }
  return pending;
}

if (!import.meta.env?.PROD) {
  await Promise.all([ensureCatalog("en"), ensureCatalog("zh")]);
}

function format(
  locale: Locale,
  key: Key,
  values?: Record<string, string | number>,
) {
  const dictionary = catalogs[locale] ?? catalogs.en ?? catalogs.zh;
  const template = dictionary?.[key] ?? key;
  return template.replace(
    /\{(\w+)\}/g,
    (match, name: string) => values?.[name]?.toString() ?? match,
  );
}

export function translator(locale: Locale): Translate {
  return (key, ...args) => format(locale, key, args[0]);
}
