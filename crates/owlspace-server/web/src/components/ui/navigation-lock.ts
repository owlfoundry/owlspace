import { createContext, useContext, useLayoutEffect } from "react";

/** A settings shell can fence Router navigation while a modal is committed to a pending operation. */
export const NavigationLockContext = createContext<(() => () => void) | null>(
  null,
);

export function useNavigationLock(locked: boolean) {
  const acquire = useContext(NavigationLockContext);
  useLayoutEffect(() => {
    if (locked) return acquire?.();
  }, [acquire, locked]);
}

/** Mark an unsaved edit; a query key identifies a resource change within a settings page. */
export const NavigationDraftContext = createContext<
  ((_queryKey?: string) => () => void) | null
>(null);

export function useNavigationDraft(dirty: boolean, queryKey?: string) {
  const acquire = useContext(NavigationDraftContext);
  useLayoutEffect(() => {
    if (dirty) return acquire?.(queryKey);
  }, [acquire, dirty, queryKey]);
}
