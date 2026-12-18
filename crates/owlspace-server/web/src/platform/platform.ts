export const desktopQuery = "(min-width: 960px)";
const standaloneQuery = "(display-mode: standalone)";
export const overlayQuery = "(display-mode: window-controls-overlay)";

type Platform = Pick<Navigator, "platform" | "userAgent" | "maxTouchPoints">;
type AppNavigator = Navigator & {
  standalone?: boolean;
  windowControlsOverlay?: EventTarget & {
    readonly visible: boolean;
    getTitlebarAreaRect(): DOMRect;
  };
};

export function isAppleMobile(device: Platform = navigator) {
  return (
    /iPhone|iPod|iPad/i.test(`${device.platform} ${device.userAgent}`) ||
    (/^Mac/i.test(device.platform) && device.maxTouchPoints > 1)
  );
}

export function isMacDesktop(device: Platform = navigator) {
  return (
    !isAppleMobile(device) && /Mac/i.test(device.platform || device.userAgent)
  );
}

export function usesCommandKey(device: Platform = navigator) {
  return /Mac|iPhone|iPod|iPad/i.test(device.platform || device.userAgent);
}

export function modifierLabel(device: Platform = navigator) {
  return usesCommandKey(device) ? "⌘" : "Ctrl";
}

export function isStandalone(host: Window = window) {
  return (
    (host.navigator as AppNavigator).standalone === true ||
    host.matchMedia(standaloneQuery).matches ||
    host.matchMedia(overlayQuery).matches
  );
}

export function subscribeStandalone(change: () => void, host: Window = window) {
  const queries = [standaloneQuery, overlayQuery].map((query) =>
    host.matchMedia(query),
  );
  for (const query of queries) query.addEventListener("change", change);
  return () => {
    for (const query of queries) query.removeEventListener("change", change);
  };
}

export function titlebarLayout(
  overlay: boolean,
  width: number,
  isDesktopWidth: boolean,
  device: Platform = navigator,
) {
  if (!overlay) return undefined;
  return isDesktopWidth && width >= 240 && isMacDesktop(device)
    ? "integrated"
    : "standalone";
}

export function readTitlebar(host: Window = window) {
  const overlay = (host.navigator as AppNavigator).windowControlsOverlay;
  return titlebarLayout(
    host.matchMedia(overlayQuery).matches && overlay?.visible === true,
    overlay?.getTitlebarAreaRect().width ?? 0,
    host.matchMedia(desktopQuery).matches,
    host.navigator,
  );
}

export function subscribeTitlebar(change: () => void, host: Window = window) {
  const mode = host.matchMedia(overlayQuery);
  const overlay = (host.navigator as AppNavigator).windowControlsOverlay;
  mode.addEventListener("change", change);
  overlay?.addEventListener("geometrychange", change);
  host.addEventListener("resize", change);
  return () => {
    mode.removeEventListener("change", change);
    overlay?.removeEventListener("geometrychange", change);
    host.removeEventListener("resize", change);
  };
}
