import {
  createContext,
  useContext,
  useEffect,
  useState,
  type ReactNode,
} from "react";
import { Select } from "./components/ui/Primitives";

type Theme = "system" | "light" | "dark";
const storageKey = "owlspace.theme";
const ThemeContext = createContext<{
  theme: Theme;
  choose: (_theme: Theme) => void;
}>({ theme: "system", choose: () => {} });

function read(): Theme {
  try {
    const stored = localStorage.getItem(storageKey);
    if (stored === "light" || stored === "dark") return stored;
  } catch {
    /* The system setting still works without storage. */
  }
  return "system";
}

export function ThemeProvider({ children }: { children: ReactNode }) {
  const [theme, setTheme] = useState<Theme>(read);
  useEffect(() => {
    const media = matchMedia("(prefers-color-scheme: dark)");
    const apply = () => {
      document.documentElement.dataset.theme =
        theme === "system" ? (media.matches ? "dark" : "light") : theme;
    };
    apply();
    const sync = (event: StorageEvent) => {
      if (event.key === storageKey) setTheme(read());
    };
    media.addEventListener("change", apply);
    window.addEventListener("storage", sync);
    return () => {
      media.removeEventListener("change", apply);
      window.removeEventListener("storage", sync);
    };
  }, [theme]);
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
  const { theme, choose } = useContext(ThemeContext);
  return (
    <Select
      className={compact ? "theme-compact" : ""}
      aria-label={compact ? "Sidebar theme preference" : "Theme preference"}
      value={theme}
      onChange={(event) => {
        const value = event.target.value;
        if (value === "system" || value === "light" || value === "dark")
          choose(value);
      }}
    >
      <option value="system">System</option>
      <option value="light">Light</option>
      <option value="dark">Dark</option>
    </Select>
  );
}
