type NavigationEntry = {
  index: number;
  url: string | null;
  sameDocument: boolean;
};
type AppNavigation = EventTarget & {
  currentEntry: NavigationEntry | null;
  entries(): NavigationEntry[];
  canGoBack: boolean;
  canGoForward: boolean;
  back(): { committed?: Promise<unknown>; finished?: Promise<unknown> };
  forward(): { committed?: Promise<unknown>; finished?: Promise<unknown> };
};

export const browserNavigation = (host = window) =>
  (host as Window & { navigation?: AppNavigation }).navigation;

let maxIndex = 0;
export function observeHistory(action: string, state: { idx?: number } | null) {
  const index = state?.idx;
  if (typeof index !== "number") return;
  maxIndex = action === "PUSH" ? index : Math.max(maxIndex, index);
}

export function appHistory(base: string, host = window) {
  const navigation = browserNavigation(host);
  const entry = navigation?.currentEntry;
  const index = host.history.state?.idx;
  const hasIndex = typeof index === "number";
  const entries = navigation?.entries();
  if (entry && entries?.[entry.index] && hasIndex) {
    const inside = (target?: NavigationEntry) => {
      if (!target?.sameDocument || !target.url) return false;
      const url = new URL(target.url);
      return (
        url.origin === host.location.origin && url.pathname.startsWith(base)
      );
    };
    return {
      back: navigation.canGoBack && inside(entries[entry.index - 1]),
      forward: navigation.canGoForward && inside(entries[entry.index + 1]),
      navigation,
    };
  }
  return { back: hasIndex && index > 0, forward: hasIndex && index < maxIndex };
}
