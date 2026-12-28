import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { useBlocker, type BlockerFunction } from "react-router";
import { Button, Dialog } from "../components/ui";
import {
  NavigationDraftContext,
  NavigationLockContext,
  type DraftWarning,
} from "../components/ui/navigation-lock";
import { useLocale } from "../i18n/provider";
import {
  blockAgentContextNavigation,
  type BlockOrgScope,
  type Section,
} from "../routes";

export function useShellGuard(
  externalLock: boolean,
  pageDirty = false,
  orgScope?: BlockOrgScope,
) {
  const [locks, setLocks] = useState(0);
  const acquireLock = useCallback(() => {
    setLocks((count) => count + 1);
    return () => setLocks((count) => count - 1);
  }, []);
  const [drafts, setDrafts] = useState<
    { key?: string; warning?: DraftWarning }[]
  >([]);
  const acquireDraft = useCallback((key?: string, warning?: DraftWarning) => {
    const draft = { ...(key ? { key } : {}), ...(warning ? { warning } : {}) };
    setDrafts((current) => [...current, draft]);
    return () =>
      setDrafts((current) => current.filter((entry) => entry !== draft));
  }, []);
  const locked = externalLock || locks > 0;
  const dirty = pageDirty || drafts.length > 0;
  const [leave, setLeave] = useState<(() => void) | null>(null);
  const approvedUnload = useRef(false);
  const orgScopeRef = useRef(orgScope);
  orgScopeRef.current = orgScope;
  const shouldBlock = useCallback<BlockerFunction>(
    (attempt) =>
      blockAgentContextNavigation(
        attempt,
        locked,
        pageDirty,
        drafts.map(({ key }) => key),
        orgScopeRef.current,
      ),
    [locked, pageDirty, drafts],
  );
  const blocker = useBlocker(shouldBlock);
  useEffect(() => {
    if (locked || !dirty) {
      if (blocker.state === "blocked") blocker.reset();
      setLeave(null);
    }
  }, [blocker, locked, dirty]);
  useEffect(() => {
    if (!locked && !dirty) return;
    const prevent = (event: BeforeUnloadEvent) => {
      if (!approvedUnload.current) event.preventDefault();
    };
    window.addEventListener("beforeunload", prevent);
    return () => window.removeEventListener("beforeunload", prevent);
  }, [locked, dirty]);
  function run(action: (_discarded: boolean) => void) {
    if (locked) return;
    if (dirty) setLeave(() => () => action(true));
    else action(false);
  }
  return {
    acquireLock,
    acquireDraft,
    locked,
    confirming: blocker.state === "blocked" || !!leave,
    warning: drafts.find(({ warning }) => warning)?.warning,
    run,
    openExternal: (path: string, replace = false) =>
      run(() => {
        approvedUnload.current = true;
        try {
          if (replace) location.replace(path);
          else location.assign(path);
        } catch (error) {
          approvedUnload.current = false;
          throw error;
        }
      }),
    cancel: () => {
      if (blocker.state === "blocked") blocker.reset();
      setLeave(null);
    },
    discard: () => {
      if (blocker.state === "blocked") blocker.proceed();
      else leave?.();
      setLeave(null);
    },
  };
}

type Guard = ReturnType<typeof useShellGuard>;
const GuardContext = createContext<Pick<
  Guard,
  "run" | "openExternal" | "locked"
> | null>(null);
export const useLocalNavigation = () => useContext(GuardContext);

// A pending discussion submit navigates to its result before the dialog releases its lock.
export function WorkNavigationGuard({
  section,
  guard,
  children,
}: {
  section: Section;
  guard: Guard;
  children: ReactNode;
}) {
  return section === "agents" ||
    section === "for-agents" ||
    section === "boards" ||
    section === "cards" ? (
    <NavigationGuardScope guard={guard}>{children}</NavigationGuardScope>
  ) : (
    children
  );
}

function NavigationGuardScope({
  guard,
  children,
}: {
  guard: Guard;
  children: ReactNode;
}) {
  return (
    <GuardContext value={guard}>
      <NavigationLockContext value={guard.acquireLock}>
        <NavigationDraftContext value={guard.acquireDraft}>
          {children}
        </NavigationDraftContext>
      </NavigationLockContext>
    </GuardContext>
  );
}

export function NavigationGuard({
  guard,
  children,
}: {
  guard: Guard;
  children: ReactNode;
}) {
  const { t } = useLocale();
  return (
    <NavigationGuardScope guard={guard}>
      {children}
      {!guard.locked && guard.confirming && (
        <Dialog open title={t("context.discard")} close={guard.cancel}>
          <p>{t(guard.warning ?? "context.leaveDetail")}</p>
          <div className="row operation-actions">
            <Button onClick={guard.cancel}>{t("common.cancel")}</Button>
            <Button variant="danger" onClick={guard.discard}>
              {t("context.discard")}
            </Button>
          </div>
        </Dialog>
      )}
    </NavigationGuardScope>
  );
}
