import { Tooltip } from "../components/ui/Tooltip";
import { desktopQuery, modifierLabel } from "../platform/platform";
import { useEffect, type RefObject } from "react";
import { Icon, Kbd } from "../components/ui";
import { useLocale } from "../i18n/provider";

export function SidebarSearch({ onClick }: { onClick: () => void }) {
  const { t } = useLocale();
  const shortcut = `${modifierLabel()} K`;
  return (
    <Tooltip text={t("nav.openPalette")}>
      <button
        className="search-trigger"
        type="button"
        aria-label={t("nav.search")}
        aria-haspopup="dialog"
        onClick={onClick}
      >
        <Icon name="search" />
        <span>{t("nav.search")}</span>
        <Kbd>{shortcut}</Kbd>
      </button>
    </Tooltip>
  );
}

export function SkipLink() {
  const { t } = useLocale();
  return (
    <a
      className="skip-link"
      href="#workspace-content"
      onClick={(event) => {
        const content = document.getElementById("workspace-content");
        if (!content) return;
        // Move focus without adding an untracked fragment history entry.
        event.preventDefault();
        content.focus({ preventScroll: true });
        const { top } = content.getBoundingClientRect();
        if (top < 0 || top >= window.innerHeight) content.scrollIntoView();
      }}
    >
      {t("nav.skip")}
    </a>
  );
}

export function ConnectionStatus({ reconnecting }: { reconnecting: boolean }) {
  const { t } = useLocale();
  return reconnecting ? (
    <div className="connection-status" role="status">
      {t("nav.reconnecting")}
    </div>
  ) : null;
}

export function useCloseDrawerOnDesktop(
  open: boolean,
  setOpen: (_open: boolean) => void,
  desktopFocus: RefObject<HTMLElement | null>,
) {
  useEffect(() => {
    if (!open) return;
    const desktop = window.matchMedia(desktopQuery);
    function closeOnDesktop() {
      if (!desktop.matches) return;
      setOpen(false);
      requestAnimationFrame(() => desktopFocus.current?.focus());
    }
    closeOnDesktop();
    desktop.addEventListener("change", closeOnDesktop);
    return () => desktop.removeEventListener("change", closeOnDesktop);
  }, [open, setOpen, desktopFocus]);
}
