import { useEffect, useRef, useState } from "react";
import { LOCALES, localeMeta, type Locale } from "../i18n/schema";
import { GlobeIcon, MoonIcon, SunIcon } from "./Icons";
import { Button } from "./ui/Primitives";

export interface HeaderControlsProps {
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
  const [dark, setDark] = useState(false);
  const [open, setOpen] = useState(false);
  const root = useRef<HTMLDivElement>(null);
  const trigger = useRef<HTMLButtonElement>(null);
  const listId = "header-languages";
  const meta = localeMeta(locale);

  useEffect(
    () => setDark(document.documentElement.dataset.theme === "dark"),
    [],
  );
  useEffect(() => {
    if (!open) return;
    const closeOutside = (event: PointerEvent) => {
      if (!root.current?.contains(event.target as Node)) setOpen(false);
    };
    const closeOnEscape = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        setOpen(false);
        trigger.current?.focus();
      }
    };
    document.addEventListener("pointerdown", closeOutside);
    document.addEventListener("keydown", closeOnEscape);
    return () => {
      document.removeEventListener("pointerdown", closeOutside);
      document.removeEventListener("keydown", closeOnEscape);
    };
  }, [open]);

  function toggleTheme() {
    const next = document.documentElement.dataset.theme !== "dark";
    const value = next ? "dark" : "light";
    document.documentElement.dataset.theme = value;
    const chrome = document.querySelector('meta[name="theme-color"]');
    const color = chrome?.getAttribute(`data-${value}`);
    if (color) chrome?.setAttribute("content", color);
    setDark(next);
    try {
      localStorage.setItem("owlspace-theme", value);
    } catch {
      // The theme still applies when storage is unavailable.
    }
  }

  return (
    <div className="header-controls">
      {language && (
        <div
          className="language-control"
          ref={root}
          onBlur={(event) => {
            if (!event.currentTarget.contains(event.relatedTarget))
              setOpen(false);
          }}
        >
          <button
            type="button"
            ref={trigger}
            className="ui-button ui-button--quiet language-trigger"
            aria-label={language}
            aria-expanded={open}
            aria-controls={listId}
            onClick={() => setOpen(!open)}
          >
            <GlobeIcon className="ui-icon" />
            <span>{meta.shortLabel}</span>
          </button>
          <ul id={listId} className="language-list" hidden={!open}>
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
                    aria-current={code === locale ? "page" : undefined}
                    onClick={() => {
                      try {
                        localStorage.setItem("owlspace-locale", code);
                      } catch {
                        // Ignore storage errors in restricted browsing modes.
                      }
                    }}
                  >
                    {item.nativeLabel}
                  </a>
                </li>
              );
            })}
          </ul>
        </div>
      )}
      <Button
        variant="quiet"
        className="theme-toggle"
        aria-label={theme}
        aria-pressed={dark}
        onClick={toggleTheme}
      >
        <MoonIcon className="ui-icon theme-moon" />
        <SunIcon className="ui-icon theme-sun" />
      </Button>
    </div>
  );
}
