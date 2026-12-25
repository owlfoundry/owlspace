import { useEffect, useState, type ReactNode } from "react";
import { useLocation, useNavigate } from "react-router";
import { basePath } from "../api/session";
import { Button, Icon } from "../components/ui";
import { useLocale } from "../i18n/provider";
import { appHistory, browserNavigation } from "../platform/desktop-history";

export function DesktopNavigation({ locked }: { locked: boolean }) {
  const { t } = useLocale();
  const navigate = useNavigate();
  useLocation(); // React Router commits update the history index fallback.
  const [, update] = useState(0);
  useEffect(() => {
    const navigation = browserNavigation();
    const refresh = () => update((n) => n + 1);
    navigation?.addEventListener("currententrychange", refresh);
    return () => navigation?.removeEventListener("currententrychange", refresh);
  }, []);
  const history = appHistory(basePath);
  function traverse(direction: "back" | "forward") {
    const current = appHistory(basePath);
    if (locked || !current[direction]) return;
    // Traversal emits POP through React Router's history and useBlocker.
    if (current.navigation) {
      const result = current.navigation[direction]();
      void result.committed?.catch(() => {});
      void result.finished?.catch(() => {});
    } else void navigate(direction === "back" ? -1 : 1);
  }
  return (
    <div
      className="window-history"
      role="group"
      aria-label={t("window.history")}
    >
      {(["back", "forward"] as const).map((direction) => (
        <Button
          key={direction}
          className={`window-history-${direction}`}
          variant="quiet"
          size="sm"
          aria-label={t(`window.${direction}`)}
          tooltip={t(`window.${direction}`)}
          disabled={locked || !history[direction]}
          icon={<Icon name="back" />}
          onClick={() => traverse(direction)}
        />
      ))}
    </div>
  );
}

export function WindowTitlebar({
  desktopToggle,
  onMenu,
  drawer,
  locked,
}: {
  desktopToggle: ReactNode;
  onMenu: () => void;
  drawer: boolean;
  locked: boolean;
}) {
  const { t } = useLocale();
  return (
    <div className="window-titlebar">
      <div className="window-titlebar-controls">
        <Button
          className="mobile-menu"
          variant="quiet"
          size="sm"
          aria-label={t("nav.open")}
          aria-haspopup="dialog"
          aria-expanded={drawer}
          disabled={locked}
          icon={<Icon name="menu" />}
          onClick={onMenu}
        />
        {desktopToggle}
        <DesktopNavigation locked={locked} />
      </div>
    </div>
  );
}
