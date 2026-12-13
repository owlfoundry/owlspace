import { useInfiniteQuery } from "@tanstack/react-query";
import { api, required } from "../../api/session";
import { readable, titleCase, type Scope } from "../../api/workspace";
import {
  Button,
  Dialog,
  ErrorState,
  Pill,
  Skeleton,
} from "../../components/ui";
import {
  type Webhook,
  hookKey,
  orgRegistration,
  wsRegistration,
} from "./model";

export function Deliveries({
  scope,
  defaults,
  entry,
  close,
}: {
  scope: Scope;
  defaults: boolean;
  entry: Webhook;
  close: () => void;
}) {
  const history = useInfiniteQuery({
    queryKey: [...hookKey(scope, defaults), entry.id, "deliveries"],
    initialPageParam: "",
    queryFn: async ({ pageParam, signal }) => {
      const query = pageParam ? { cursor: pageParam } : {};
      return required(
        defaults
          ? await api.GET(`${orgRegistration}/deliveries`, {
              params: { path: { org: scope.org, webhook: entry.id }, query },
              signal,
            })
          : await api.GET(`${wsRegistration}/deliveries`, {
              params: { path: { ...scope, webhook: entry.id }, query },
              signal,
            }),
      );
    },
    getNextPageParam: (page) => page.next_cursor ?? undefined,
  });
  const deliveries =
    readable(history)?.pages.flatMap((page) => page.deliveries) ?? [];
  return (
    <Dialog open close={close} title="Delivery history">
      <p className="collab-name">
        <code>{entry.url}</code>
      </p>
      <Button
        disabled={history.isFetching}
        onClick={() => void history.refetch()}
      >
        Refresh history
      </Button>
      <ErrorState error={history.error} />
      {history.isPending ? (
        <Skeleton label="Loading deliveries" />
      ) : !deliveries.length ? (
        <p className="muted">No deliveries recorded.</p>
      ) : (
        <div className="history-scroll">
          <table className="history-table">
            <thead>
              <tr>
                <th scope="col">Event</th>
                <th scope="col">Status</th>
                <th scope="col">Attempts</th>
                <th scope="col">Recorded</th>
              </tr>
            </thead>
            <tbody>
              {deliveries.map((row) => (
                <tr key={row.id}>
                  <td>
                    <strong>{row.event_type}</strong>
                    {row.outcome_code && (
                      <small>{titleCase(row.outcome_code)}</small>
                    )}
                  </td>
                  <td>
                    <Pill>{titleCase(row.state)}</Pill>
                    {row.last_http_status != null && (
                      <small>HTTP {row.last_http_status}</small>
                    )}
                  </td>
                  <td>{row.attempt_count}</td>
                  <td>
                    <time dateTime={row.created_at}>
                      {new Date(row.created_at).toLocaleString()}
                    </time>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
      {history.hasNextPage && (
        <Button
          disabled={history.isFetchingNextPage}
          onClick={() => void history.fetchNextPage()}
        >
          Load more deliveries
        </Button>
      )}
    </Dialog>
  );
}
