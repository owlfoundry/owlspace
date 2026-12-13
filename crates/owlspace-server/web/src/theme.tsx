import { useEffect, useState } from "react";
import { Select } from "./components/ui/Primitives";

type Theme = "system" | "light" | "dark";
function read(): Theme {
  try {
    const stored = localStorage.getItem("owlspace.theme");
    if (stored === "light" || stored === "dark") return stored;
  } catch {
    /* The system setting still works without storage. */
  }
  return "system";
}
export function ThemePicker({ compact = false }: { compact?: boolean }) {
  const [theme, setTheme] = useState<Theme>(read);
  useEffect(() => {
    const media = matchMedia("(prefers-color-scheme: dark)");
    const apply = () => {
      document.documentElement.dataset.theme =
        theme === "system" ? (media.matches ? "dark" : "light") : theme;
    };
    apply();
    const sync = (event: StorageEvent) => {
      if (event.key === "owlspace.theme") setTheme(read());
    };
    const change = () => setTheme(read());
    media.addEventListener("change", apply);
    window.addEventListener("storage", sync);
    window.addEventListener("owlspace-theme", change);
    return () => {
      media.removeEventListener("change", apply);
      window.removeEventListener("storage", sync);
      window.removeEventListener("owlspace-theme", change);
    };
  }, [theme]);
  return (
    <Select
      className={compact ? "theme-compact" : ""}
      aria-label={compact ? "Sidebar theme preference" : "Theme preference"}
      value={theme}
      onChange={(event) => {
        const value = event.target.value as Theme;
        setTheme(value);
        try {
          localStorage.setItem("owlspace.theme", value);
          window.dispatchEvent(new Event("owlspace-theme"));
        } catch {
          /* Keep the current selection in memory. */
        }
      }}
    >
      <option value="system">System</option>
      <option value="light">Light</option>
      <option value="dark">Dark</option>
    </Select>
  );
}
