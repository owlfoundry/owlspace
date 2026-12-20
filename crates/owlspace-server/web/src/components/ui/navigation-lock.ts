export type DraftWarning =
  | "runtime.tokenCloseWarning"
  | "cloud.closeSetupWarning"
  | "runtimeAccounts.leaveLogin";
import { createContext, useContext, useLayoutEffect } from "react";

/** A shell can fence Router navigation while a modal is committed to a pending operation. */
export const NavigationLockContext = createContext<(() => () => void) | null>(
  null,
);

export function useNavigationLock(locked: boolean) {
  const acquire = useContext(NavigationLockContext);
  useLayoutEffect(() => {
    if (locked) return acquire?.();
  }, [acquire, locked]);
}

/** Mark an unsaved edit; a query key identifies a resource change within a page. */
export const NavigationDraftContext = createContext<
  ((_queryKey?: string, _warning?: DraftWarning) => () => void) | null
>(null);

export function useNavigationDraft(
  dirty: boolean,
  queryKey?: string,
  warning?: DraftWarning,
) {
  const acquire = useContext(NavigationDraftContext);
  useLayoutEffect(() => {
    if (dirty) return acquire?.(queryKey, warning);
  }, [acquire, dirty, queryKey, warning]);
}
