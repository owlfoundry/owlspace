import { useEffect, useRef, useState } from "react";
import { LOCALE_META, LOCALES, type Locale } from "../i18n/schema";
import { GlobeIcon, MoonIcon, SunIcon } from "./Icons";

interface HeaderControlsProps {
  locale: Locale;
  themeToggleLabel: string;
  languageLabel: string;
}

export function HeaderControls({
  locale,
  themeToggleLabel,
  languageLabel,
}: HeaderControlsProps) {
  const [theme, setTheme] = useState<"dark" | "light">("dark");
  const [open, setOpen] = useState(false);
  const menuRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const current = document.documentElement.dataset.theme;
    if (current === "light" || current === "dark") {
      setTheme(current);
    }
  }, []);

  useEffect(() => {
    if (!open) return;
    const onPointerDown = (event: MouseEvent) => {
      if (menuRef.current && !menuRef.current.contains(event.target as Node)) {
        setOpen(false);
      }
    };
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") setOpen(false);
    };
    document.addEventListener("mousedown", onPointerDown);
    document.addEventListener("keydown", onKeyDown);
    return () => {
      document.removeEventListener("mousedown", onPointerDown);
      document.removeEventListener("keydown", onKeyDown);
    };
  }, [open]);

  const toggleTheme = () => {
    setTheme((prev) => {
      const next = prev === "dark" ? "light" : "dark";
      document.documentElement.dataset.theme = next;
      try {
        localStorage.setItem("owlspace-theme", next);
      } catch {
        // Ignore storage errors in restricted browsing modes.
      }
      return next;
    });
  };

  return (
    <div className="flex items-center gap-2">
      <div className="relative" ref={menuRef}>
        <button
          type="button"
          onClick={() => setOpen((prev) => !prev)}
          aria-label={languageLabel}
          aria-expanded={open}
          aria-haspopup="menu"
          className="inline-flex h-8 items-center gap-1.5 rounded-md border border-owl-border bg-owl-surface px-2.5 text-xs font-medium text-owl-muted transition-colors duration-150 hover:border-owl-border-strong hover:bg-owl-surface-hover hover:text-owl-ink"
        >
          <GlobeIcon className="h-3.5 w-3.5 text-owl-subtle" />
          <span className="font-mono text-[11px]">
            {LOCALE_META[locale].shortLabel}
          </span>
        </button>
        {open && (
          <div
            role="menu"
            className="owl-panel absolute right-0 z-50 mt-1.5 w-40 rounded-lg p-1"
          >
            {LOCALES.map((code) => {
              const meta = LOCALE_META[code];
              const isActive = code === locale;
              return (
                <a
                  key={code}
                  href={meta.prefix}
                  role="menuitem"
                  hrefLang={meta.hreflang}
                  onClick={() => setOpen(false)}
                  className={`flex items-center justify-between rounded-md px-2.5 py-1.5 text-xs transition-colors duration-150 ${
                    isActive
                      ? "bg-owl-accent-soft font-medium text-owl-accent"
                      : "text-owl-muted hover:bg-owl-surface-hover hover:text-owl-ink"
                  }`}
                >
                  <span>{meta.nativeLabel}</span>
                  <span className="font-mono text-[10px] opacity-75">
                    {meta.shortLabel}
                  </span>
                </a>
              );
            })}
          </div>
        )}
      </div>

      <button
        type="button"
        onClick={toggleTheme}
        aria-label={themeToggleLabel}
        className="inline-flex h-8 w-8 items-center justify-center rounded-md border border-owl-border bg-owl-surface text-owl-muted transition-colors duration-150 hover:border-owl-border-strong hover:bg-owl-surface-hover hover:text-owl-ink"
      >
        {theme === "dark" ? (
          <SunIcon className="h-4 w-4" />
        ) : (
          <MoonIcon className="h-4 w-4" />
        )}
      </button>
    </div>
  );
}
