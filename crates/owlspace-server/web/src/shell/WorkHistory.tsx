import { createContext, useContext, useMemo } from "react";
import { useLocation, useNavigate } from "react-router";

export type InboxSource = {
  kind: "inbox";
  noticeId: string;
  group: string;
  groupPage: number;
  noticePage: number;
};

type Source = InboxSource | { kind: "search"; query: string };

export const workScroll = () => document.getElementById("workspace-scroll");

export function useWorkHistory(
  account: string,
  org: string,
  workspace: string,
) {
  const byEntry = useMemo(
    () => new Map<string, Source & { scrollTop: number }>(),
    [account, org, workspace],
  );
  const where = useLocation();
  const navigate = useNavigate();
  return {
    restore: byEntry.get(where.key),
    open(path: string, source: Source) {
      byEntry.set(where.key, {
        ...source,
        scrollTop: workScroll()?.scrollTop ?? 0,
      });
      // Keep the source's history entry intact. Only the opaque key crosses into route state.
      void navigate(path, { state: { workSource: where.key } });
    },
    back() {
      const source = (where.state as { workSource?: string } | null)
        ?.workSource;
      if (!source || !byEntry.has(source)) return false;
      void navigate(-1);
      return true;
    },
  };
}

export const WorkHistory = createContext<ReturnType<
  typeof useWorkHistory
> | null>(null);
export const useWorkEntry = () => useContext(WorkHistory);
