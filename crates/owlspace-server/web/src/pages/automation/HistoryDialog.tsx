import { formatDate } from "../../i18n/locale";
import { codeLabel } from "../../i18n/labels";
import { useLocale } from "../../i18n/provider";
import { useInfiniteQuery } from "@tanstack/react-query";
import { useState } from "react";
import { api, required } from "../../api/session";
import {
  readable,
  workspaceApi,
  workspaceKey,
  type Scope,
} from "../../api/workspace";
import {
  Button,
  Dialog,
  ErrorState,
  Pill,
  Skeleton,
} from "../../components/ui";
import {
  type Kind,
  type Config,
  type Agent,
  scheduleApi,
  triggerApi,
  agentLabel,
} from "./model";

export function History({
  scope,
  kind,
  entry,
  agents,
  close,
}: {
  scope: Scope;
  kind: Kind;
  entry: Config;
  agents: Agent[];
  close: () => void;
}) {
  const { locale, t } = useLocale();
  const [changes, setChanges] = useState(false);
  const runs = useInfiniteQuery({
    queryKey: workspaceKey(scope, "automation", kind, entry.id, "runs"),
    enabled: !changes,
    initialPageParam: "",
    queryFn: async ({ pageParam, signal }) => {
      const query = pageParam ? { cursor: pageParam } : {};
      if (kind === "schedule")
        return required(
          await api.GET(`${scheduleApi}/runs`, {
            params: { path: { ...scope, schedule: entry.id }, query },
            signal,
          }),
        );
      return required(
        await api.GET(`${triggerApi}/runs`, {
          params: { path: { ...scope, trigger: entry.id }, query },
          signal,
        }),
      );
    },
    getNextPageParam: (page) => page.next_cursor ?? undefined,
  });
  const activity = useInfiniteQuery({
    queryKey: workspaceKey(scope, "automation", kind, "changes"),
    enabled: changes,
    initialPageParam: "",
    queryFn: async ({ pageParam, signal }) =>
      required(
        await api.GET(`${workspaceApi}/events`, {
          params: {
            path: scope,
            query: {
              resource_kind: kind,
              limit: 100,
              ...(pageParam ? { cursor: pageParam } : {}),
            },
          },
          signal,
        }),
      ),
    getNextPageParam: (page) =>
      page.next_cursor === page.snapshot_cursor ? undefined : page.next_cursor,
  });
  const history =
    readable(activity)
      ?.pages.flatMap((page) => page.events)
      .filter(({ resource_id }) => resource_id === entry.id)
      .reverse() ?? [];
  const executions =
    readable(runs)?.pages.flatMap((page) => [...page.runs]) ?? [];
  const view = changes ? activity : runs;
  return (
    <Dialog
      open
      title={t("automation.historyFor", { name: entry.name })}
      close={close}
    >
      <nav
        className="automation-history-tabs row"
        aria-label={t("historyDialog.historyType")}
      >
        <Button
          variant="quiet"
          aria-pressed={!changes}
          onClick={() => setChanges(false)}
        >
          {t("historyDialog.runHistory")}
        </Button>
        <Button
          variant="quiet"
          aria-pressed={changes}
          onClick={() => setChanges(true)}
        >
          {t("historyDialog.changeHistory")}
        </Button>
      </nav>
      <ErrorState error={view.error} />
      {view.isPending ? (
        <Skeleton label={t("historyDialog.loadingHistory")} />
      ) : changes ? (
        <ul className="collab-list">
          {history.map((event) => (
            <li className="collab-item" key={event.event_id}>
              <strong>
                {codeLabel(
                  t,
                  event.event_type.split(".").at(-1) ?? event.event_type,
                )}
              </strong>
              <span className="meta">
                {formatDate(locale, event.occurred_at)}{" "}
                {t("historyDialog.revision")} {event.resource_revision ?? "—"}
              </span>
            </li>
          ))}
          {!history.length && (
            <li className="collab-item muted">
              {t(
                activity.hasNextPage
                  ? "historyDialog.noMatchesOnPage"
                  : "historyDialog.noChangesInTheseRetainedEvents",
              )}
            </li>
          )}
        </ul>
      ) : (
        <ul className="collab-list">
          {executions.map((run) => (
            <li className="collab-item" key={run.id}>
              <div className="row spread collab-wrap">
                <strong>
                  {run.selected_agent_id
                    ? agentLabel(agents, run.selected_agent_id)
                    : t("historyDialog.noAgentSelected")}
                </strong>
                <Pill>{codeLabel(t, run.state)}</Pill>
              </div>
              <span className="meta">
                {formatDate(locale, run.created_at)}
                {run.reason && ` · ${codeLabel(t, run.reason)}`}
              </span>
            </li>
          ))}
          {!executions.length && (
            <li className="collab-item muted">
              {t(
                runs.hasNextPage
                  ? "historyDialog.noMatchesOnPage"
                  : "historyDialog.noRunsRecorded",
              )}
            </li>
          )}
        </ul>
      )}
      {view.hasNextPage && (
        <Button
          disabled={view.isFetchingNextPage}
          onClick={() => void view.fetchNextPage()}
        >
          {t(changes ? "automation.loadChanges" : "automation.loadRuns")}
        </Button>
      )}
    </Dialog>
  );
}
