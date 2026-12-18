import type { WebhookScope } from "./model";
import { codeLabel } from "../../i18n/labels";
import { formatDate } from "../../i18n/locale";
import { useLocale } from "../../i18n/provider";
import { useInfiniteQuery } from "@tanstack/react-query";
import { api, required } from "../../api/session";
import { readable } from "../../api/workspace";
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
  entry,
  close,
}: {
  scope: WebhookScope;
  entry: Webhook;
  close: () => void;
}) {
  const { locale, t } = useLocale();
  const history = useInfiniteQuery({
    queryKey: [...hookKey(scope), entry.id, "deliveries"],
    initialPageParam: "",
    queryFn: async ({ pageParam, signal }) => {
      const query = pageParam ? { cursor: pageParam } : {};
      return required(
        !("workspace" in scope)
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
    <Dialog open close={close} title={t("deliveryHistory.deliveryHistory")}>
      <p className="collab-name">
        <code>{entry.url}</code>
      </p>
      <Button
        disabled={history.isFetching}
        onClick={() => void history.refetch()}
      >
        {t("deliveryHistory.refreshHistory")}
      </Button>
      <ErrorState error={history.error} />
      {history.isPending ? (
        <Skeleton label={t("deliveryHistory.loadingDeliveries")} />
      ) : !deliveries.length ? (
        <p className="muted">{t("deliveryHistory.noDeliveriesRecorded")}</p>
      ) : (
        <div className="history-scroll">
          <table className="history-table">
            <thead>
              <tr>
                <th scope="col">{t("scheduleDialog.event")}</th>
                <th scope="col">{t("deliveryHistory.status")}</th>
                <th scope="col">{t("deliveryHistory.attempts")}</th>
                <th scope="col">{t("deliveryHistory.recorded")}</th>
              </tr>
            </thead>
            <tbody>
              {deliveries.map((row) => (
                <tr key={row.id}>
                  <td>
                    <strong>{codeLabel(t, row.event_type)}</strong>
                    {row.outcome_code && (
                      <small>{codeLabel(t, row.outcome_code)}</small>
                    )}
                  </td>
                  <td>
                    <Pill>{codeLabel(t, row.state)}</Pill>
                    {row.last_http_status != null && (
                      <small>HTTP {row.last_http_status}</small>
                    )}
                  </td>
                  <td>{row.attempt_count}</td>
                  <td>
                    <time dateTime={row.created_at}>
                      {formatDate(locale, row.created_at)}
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
          {t("deliveryHistory.loadMoreDeliveries")}
        </Button>
      )}
    </Dialog>
  );
}
