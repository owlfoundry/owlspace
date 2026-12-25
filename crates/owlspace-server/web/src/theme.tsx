import { desktopQuery } from "./platform/platform";
import { useWindowControlsOverlay } from "./platform/window-mode";
import { useLocale } from "./i18n/provider";
import {
  createContext,
  useContext,
  useLayoutEffect,
  useState,
  type ReactNode,
} from "react";
import { Icon, SegmentedControl } from "./components/ui";

type Theme = "system" | "light" | "dark";
const storageKey = "owlspace.theme";
const siteStorageKey = "owlspace-theme";
const ThemeContext = createContext<{
  theme: Theme;
  choose: (_theme: Theme) => void;
}>({ theme: "system", choose: () => {} });

function read(): Theme {
  try {
    const stored =
      localStorage.getItem(storageKey) ?? localStorage.getItem(siteStorageKey);
    if (stored === "light" || stored === "dark") return stored;
  } catch {
    /* The system setting still works without storage. */
  }
  return "system";
}

export function ThemeProvider({ children }: { children: ReactNode }) {
  const [theme, setTheme] = useState<Theme>(read);
  const titlebar = useWindowControlsOverlay();
  useLayoutEffect(() => {
    const width = matchMedia(desktopQuery);
    const media = matchMedia("(prefers-color-scheme: dark)");
    const apply = () => {
      const root = document.documentElement;
      root.dataset.theme =
        theme === "system" ? (media.matches ? "dark" : "light") : theme;
      root.toggleAttribute("data-window-overlay", titlebar !== undefined);
      const token = width.matches || titlebar ? "--owl-shell" : "--owl-surface";
      const color = getComputedStyle(root).getPropertyValue(token).trim();
      const meta = document.querySelector<HTMLMetaElement>(
        'meta[name="theme-color"]',
      );
      if (meta && color) meta.content = color;
    };
    apply();
    const sync = (event: StorageEvent) => {
      if (event.key === storageKey || event.key === siteStorageKey)
        setTheme(read());
    };
    width.addEventListener("change", apply);
    media.addEventListener("change", apply);
    window.addEventListener("storage", sync);
    return () => {
      width.removeEventListener("change", apply);
      media.removeEventListener("change", apply);
      window.removeEventListener("storage", sync);
    };
  }, [theme, titlebar]);
  const choose = (value: Theme) => {
    setTheme(value);
    try {
      localStorage.setItem(storageKey, value);
    } catch {
      /* Keep this choice in memory. */
    }
  };
  return (
    <ThemeContext.Provider value={{ theme, choose }}>
      {children}
    </ThemeContext.Provider>
  );
}

export function ThemePicker({ compact = false }: { compact?: boolean }) {
  const { t } = useLocale();
  const { theme, choose } = useContext(ThemeContext);
  return (
    <SegmentedControl
      label={
        compact ? t("theme.sidebarThemePreference") : t("theme.themePreference")
      }
      compact={compact}
      value={theme}
      onChange={choose}
      options={[
        { value: "light", label: t("theme.light"), icon: <Icon name="sun" /> },
        { value: "dark", label: t("theme.dark"), icon: <Icon name="moon" /> },
        {
          value: "system",
          label: t("theme.system"),
          icon: <Icon name="monitor" />,
        },
      ]}
    />
  );
}
