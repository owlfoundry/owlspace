import {
  createContext,
  useContext,
  useEffect,
  useLayoutEffect,
  useState,
  type ReactNode,
} from "react";
import { translator, type Translate } from "./translate";
export type { Key, Translate } from "./translate";
import {
  languageTag,
  resolveLocale,
  type Locale,
  type LocalePreference,
} from "./locale";

const key = "owlspace.locale";
let preferenceMemory: LocalePreference | undefined;
function initialPreference(): LocalePreference {
  try {
    const value = localStorage.getItem(key);
    if (value !== null)
      return value === "en" || value === "zh" ? value : "system";
    const site = localStorage.getItem("owlspace-locale");
    if (site === "zh" || site === "zh-tw") return "zh";
    return site === "en" ? "en" : "system";
  } catch {
    return preferenceMemory ?? "system";
  }
}

const selectedLocale = (pref: LocalePreference) =>
  pref === "system" ? resolveLocale(navigator.languages) : pref;
function configureDocument(locale: Locale) {
  document.documentElement.lang = languageTag(locale);
  document.documentElement.dir = "ltr";
}
export function initializeLocale() {
  configureDocument(selectedLocale(initialPreference()));
}

const Context = createContext<{
  locale: Locale;
  preference: LocalePreference;
  setPreference: (_next: LocalePreference) => void;
  t: Translate;
}>({
  locale: "en",
  preference: "system",
  setPreference: () => {},
  t: translator("en"),
});

export function LocaleProvider({ children }: { children: ReactNode }) {
  const [preference, setPreference] = useState(initialPreference);
  const [systemLocale, setSystemLocale] = useState(() =>
    resolveLocale(navigator.languages),
  );
  const locale = preference === "system" ? systemLocale : preference;
  useLayoutEffect(() => configureDocument(locale), [locale]);
  useEffect(() => {
    if (!import.meta.env.PROD || !("serviceWorker" in navigator)) return;
    let canceled = false;
    void navigator.serviceWorker.ready
      .then(({ active }) => {
        if (!canceled)
          active?.postMessage({
            type: "owlspace:notification-locale",
            locale: preference,
          });
      })
      .catch(() => {});
    return () => {
      canceled = true;
    };
  }, [preference]);
  useEffect(() => {
    const onLanguage = () =>
      setSystemLocale(resolveLocale(navigator.languages));
    window.addEventListener("languagechange", onLanguage);
    return () => window.removeEventListener("languagechange", onLanguage);
  }, []);
  return (
    <Context.Provider
      value={{
        locale,
        preference,
        setPreference: (next) => {
          preferenceMemory = next;
          try {
            localStorage.setItem(key, next);
          } catch {
            /* The active tab keeps its selection in memory. */
          }
          setPreference(next);
        },
        t: translator(locale),
      }}
    >
      {children}
    </Context.Provider>
  );
}

export const useLocale = () => useContext(Context);
