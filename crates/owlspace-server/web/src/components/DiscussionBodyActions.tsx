import { useQuery } from "@tanstack/react-query";
import { useEffect, useRef, useState } from "react";
import {
  completeDiscussion,
  discussionDetailKey,
  needsDiscussionDetail,
} from "../api/discussion-projection";
import { formatBytes } from "../api/format";
import { ApiError, useScopeGeneration } from "../api/session";
import { accessLost, type Scope } from "../api/workspace";
import { useLocale } from "../i18n/provider";
import { Button, ErrorState } from "./ui";
import { useAction } from "./ui/action";

type Detail = { id: string; revision: number; body: string };
type Summary = Parameters<typeof needsDiscussionDetail>[0];

export function useDiscussionBody<T extends Detail>({
  scope,
  domain,
  owner,
  summary,
  deleted,
  fetchDetail,
  refresh,
}: {
  scope: Scope;
  domain: "channels" | "cards";
  owner: string;
  summary: Summary & T;
  deleted: boolean;
  fetchDetail: (_signal: AbortSignal) => Promise<T>;
  refresh: () => Promise<unknown>;
}) {
  const generation = useScopeGeneration(scope);
  const queryKey = discussionDetailKey(
    scope,
    domain,
    owner,
    summary,
    generation,
  );
  const target = JSON.stringify(queryKey);
  const [requested, setRequested] = useState<string>();
  const expanded = requested === target;
  const truncated = !deleted && needsDiscussionDetail(summary);
  const query = useQuery({
    queryKey,
    queryFn: ({ signal }) => fetchDetail(signal),
    enabled: truncated && expanded,
    meta: { clearOnAccessLoss: true },
    staleTime: Infinity,
  });
  const error = expanded ? query.error : null;
  const unavailable = accessLost(error);
  const conflict = error instanceof ApiError && error.status === 409;
  const handled = useRef<unknown>(undefined);
  const [changed, setChanged] = useState<number>();
  const listRefresh = useAction();
  const copy = useAction();
  const [copied, setCopied] = useState<{ target: string }>();
  useEffect(() => {
    if (!copied) return;
    const timer = setTimeout(() => setCopied(undefined), 1400);
    return () => clearTimeout(timer);
  }, [copied]);
  const reloadList = () =>
    listRefresh.run(async () => {
      await refresh();
    });
  useEffect(() => {
    if ((!unavailable && !conflict) || handled.current === error) return;
    handled.current = error;
    if (conflict) setChanged(generation);
    void reloadList();
  }, [conflict, error, generation, reloadList, unavailable]);
  const reviewed =
    deleted || unavailable || conflict
      ? undefined
      : completeDiscussion<T>(summary, expanded ? query.data : undefined);
  const complete = truncated && (error || query.isStale) ? undefined : reviewed;
  return {
    generation,
    value: complete ?? summary,
    complete,
    truncated,
    copy: () => {
      if (complete?.body)
        void copy.run(async () => {
          setCopied(undefined);
          await navigator.clipboard.writeText(complete.body);
          setCopied({ target });
        });
    },
    copied: !!complete && copied?.target === target,
    copyPending: copy.pending,
    copyError: copy.error,
    reviewed,
    unavailable,
    changed: generation === changed,
    loading: expanded && query.isFetching,
    error: !unavailable && !conflict ? error : listRefresh.error,
    reloadList: conflict ? reloadList : undefined,
    refreshingList: listRefresh.pending,
    load:
      truncated && !complete && !unavailable && !conflict
        ? () => {
            setChanged(undefined);
            if (expanded) void query.refetch();
            else setRequested(target);
          }
        : undefined,
  };
}

export function DiscussionCopyButton({
  state,
}: {
  state: ReturnType<typeof useDiscussionBody>;
}) {
  const { t } = useLocale();
  return (
    <Button
      variant="quiet"
      size="sm"
      disabled={!state.complete?.body || state.copyPending}
      onClick={state.copy}
    >
      {t("discussionBody.copy")}
    </Button>
  );
}

export function DiscussionBodyActions({
  state,
  bodyBytes,
}: {
  state: ReturnType<typeof useDiscussionBody>;
  bodyBytes: number;
}) {
  const { locale, t } = useLocale();
  const { load } = state;
  if (state.unavailable)
    return <p role="status">{t("discussionBody.unavailable")}</p>;
  const error = state.error ?? state.copyError;
  if (!(state.truncated || state.changed || error || state.reloadList || load))
    return null;
  return (
    <>
      {state.changed && <p role="status">{t("discussionBody.changed")}</p>}
      <ErrorState error={error} />
      <div className="row collab-wrap">
        {state.reloadList && (
          <Button
            variant="quiet"
            size="sm"
            disabled={state.refreshingList}
            onClick={() => void state.reloadList?.()}
          >
            {t(
              state.refreshingList
                ? "common.refreshing"
                : "discussionBody.refreshList",
            )}
          </Button>
        )}
        {load && (
          <Button
            variant="quiet"
            size="sm"
            disabled={state.loading}
            onClick={load}
          >
            {state.loading
              ? t("discussionBody.loading")
              : t("discussionBody.load", {
                  size: formatBytes(bodyBytes, locale),
                })}
          </Button>
        )}
        {state.truncated && <DiscussionCopyButton state={state} />}
      </div>
    </>
  );
}
