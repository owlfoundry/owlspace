import { LOCALES, localeMeta, type Locale } from "../i18n/schema";
import { GlobeIcon, MoonIcon, SunIcon } from "./Icons";
import { Button } from "./ui/Primitives";

interface HeaderControlsProps {
  locale: Locale;
  theme: string;
  language?: string;
  languagePaths?: Partial<Record<Locale, string>>;
}

export function HeaderControls({
  locale,
  theme,
  language,
  languagePaths,
}: HeaderControlsProps) {
  return (
    <div className="header-controls">
      {language && (
        <details className="language-control">
          <summary
            className="ui-button ui-button--quiet language-trigger"
            aria-label={language}
          >
            <GlobeIcon className="ui-icon" />
            <span>{localeMeta(locale).shortLabel}</span>
          </summary>
          <ul
            id="header-languages"
            className="language-list"
            data-cloud-languages
          >
            {LOCALES.map((code) => {
              const item = localeMeta(code);
              const href = languagePaths ? languagePaths[code] : item.prefix;
              if (!href) return null;
              return (
                <li key={code}>
                  <a
                    href={href}
                    hrefLang={item.hreflang}
                    lang={item.htmlLang}
                    dir={item.dir}
                    data-locale={code}
                    aria-current={code === locale ? "page" : undefined}
                  >
                    {item.nativeLabel}
                  </a>
                </li>
              );
            })}
          </ul>
        </details>
      )}
      <Button variant="quiet" className="theme-toggle" aria-label={theme}>
        <MoonIcon className="ui-icon theme-moon" />
        <SunIcon className="ui-icon theme-sun" />
      </Button>
    </div>
  );
}
