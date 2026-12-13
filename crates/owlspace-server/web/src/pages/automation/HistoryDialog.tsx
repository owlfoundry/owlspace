import { useInfiniteQuery } from "@tanstack/react-query";
import { useState } from "react";
import { api, required } from "../../api/session";
import {
  readable,
  titleCase,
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
  time,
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
    <Dialog open title={`${entry.name} · History`} close={close}>
      <nav className="collab-tabs row" aria-label="History type">
        <Button
          variant="quiet"
          aria-pressed={!changes}
          onClick={() => setChanges(false)}
        >
          Run history
        </Button>
        <Button
          variant="quiet"
          aria-pressed={changes}
          onClick={() => setChanges(true)}
        >
          Change history
        </Button>
      </nav>
      <ErrorState error={view.error} />
      {view.isPending ? (
        <Skeleton label="Loading history" />
      ) : changes ? (
        <ul className="collab-list">
          {history.map((event) => (
            <li className="collab-item" key={event.event_id}>
              <strong>
                {titleCase(
                  event.event_type.split(".").at(-1) ?? event.event_type,
                )}
              </strong>
              <span className="meta">
                {time(event.occurred_at)} · Revision{" "}
                {event.resource_revision ?? "—"}
              </span>
            </li>
          ))}
          {!history.length && (
            <li className="collab-item muted">
              No changes in these retained events.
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
                    : "No Agent selected"}
                </strong>
                <Pill>{titleCase(run.state)}</Pill>
              </div>
              <span className="meta">
                {time(run.created_at)}
                {run.reason && ` · ${titleCase(run.reason)}`}
              </span>
            </li>
          ))}
          {!executions.length && (
            <li className="collab-item muted">No runs recorded.</li>
          )}
        </ul>
      )}
      {view.hasNextPage && (
        <Button
          disabled={view.isFetchingNextPage}
          onClick={() => void view.fetchNextPage()}
        >
          Load more {changes ? "changes" : "runs"}
        </Button>
      )}
    </Dialog>
  );
}
