import { useInfiniteQuery, useQueryClient } from "@tanstack/react-query";
import { useRef, useState } from "react";
import { formatBytes } from "../../api/format";
import { publishedPageHref } from "../../api/page-paths";
import {
  configurePage,
  listPages,
  pagesKey,
  unpublishPages,
  type PageLimits,
  type PagesScope,
  type PageSummary,
} from "../../api/pages";
import { type Schema } from "../../api/session";
import { readable } from "../../api/workspace";
import {
  Button,
  Checkbox,
  Dialog,
  EmptyState,
  ErrorState,
  FormActions,
  Pill,
  Skeleton,
} from "../../components/ui";
import { Time } from "../../components/ui/Operations";
import { useAction } from "../../components/ui/action";
import { copyText } from "../../components/ui/clipboard";
import { useLocale } from "../../i18n/provider";
import {
  ConfigurePageDialog,
  CopyPageLink,
  HostedPageLimitAction,
  PageReceipt,
  PublishPageDialog,
  type PublishSource,
} from "./PublishPageDialog";

import { PageSourcePicker } from "./PageSourcePicker";

const statusLabels = {
  active: "pages.active",
  projecting: "pages.projecting",
  suspended: "pages.suspended",
  expired: "pages.expired",
  deleted: "pages.deleted",
} as const satisfies Record<Schema<"PageStatus">, string>;

export function HostedPages({ scope }: { scope: PagesScope }) {
  const { t, locale } = useLocale();
  const queryClient = useQueryClient();
  const query = useInfiniteQuery({
    queryKey: pagesKey(scope, "list"),
    meta: { clearOnAccessLoss: true },
    initialPageParam: "",
    queryFn: ({ pageParam, signal }) =>
      listPages(scope, pageParam || undefined, signal),
    getNextPageParam: (page) => page.next_cursor ?? undefined,
  });
  const data = readable(query);
  const limits = data?.pages[0]?.limits;
  const items = data?.pages.flatMap((page) => page.items) ?? [];
  const [selected, setSelected] = useState<Set<string>>(() => new Set());
  const [confirm, setConfirm] = useState<string[]>();
  const [edit, setEdit] = useState<PageSummary>();
  const [target, setTarget] = useState<{
    page?: PageSummary;
    source?: PublishSource;
  }>();
  const [rotate, setRotate] = useState<PageSummary>();
  const [pendingProjection, setPendingProjection] = useState(false);
  const action = useAction();

  function submitUnpublish(ids: string[]) {
    void action.run(async () => {
      setPendingProjection(false);
      try {
        for (let index = 0; index < ids.length; index += 50) {
          const batch = ids.slice(index, index + 50);
          const result = await unpublishPages(scope, batch);
          const confirmed = new Set([
            ...result.unpublished_ids,
            ...result.already_inactive_ids,
            ...result.pending_projection_ids,
          ]);
          setSelected(
            (current) =>
              new Set([...current].filter((id) => !confirmed.has(id))),
          );
          setConfirm((current) => current?.filter((id) => !confirmed.has(id)));
          if (result.pending_projection_ids.length) setPendingProjection(true);
        }
        setConfirm(undefined);
      } finally {
        void queryClient.invalidateQueries({ queryKey: pagesKey(scope) });
      }
    });
  }

  function confirmUnpublish(ids: string[]) {
    // A fresh confirmation owns the exact IDs that the user selected in this Workspace.
    setConfirm(ids);
  }

  return (
    <section className="stack" aria-label={t("pages.title")}>
      <div className="files-action-bar">
        {limits && <PageQuotas scope={scope} limits={limits} />}
        <Button
          className="files-transfer-actions"
          variant="primary"
          disabled={
            !limits ||
            !(limits.can_publish.private || limits.can_publish.public)
          }
          onClick={() => setTarget({})}
        >
          {t("pages.newPage")}
        </Button>
      </div>
      {target &&
        (target.source ? (
          <PublishPageDialog
            scope={scope}
            source={target.source}
            replacing={target.page}
            close={() => setTarget(undefined)}
          />
        ) : (
          <PageSourcePicker
            scope={scope}
            title={t(target.page ? "pages.updateContent" : "pages.newPage")}
            choose={(source) => setTarget({ ...target, source })}
            close={() => setTarget(undefined)}
          />
        ))}
      {rotate && (
        <ResetPagePassword
          scope={scope}
          page={rotate}
          close={() => setRotate(undefined)}
        />
      )}
      {query.isPending && <Skeleton label={t("pages.loading")} />}
      <ErrorState error={query.error} again={() => void query.refetch()} />
      {pendingProjection && (
        <p className="meta" role="status">
          {t("pages.unpublishProjecting")}
        </p>
      )}
      {limits && selected.size > 0 && (
        <div className="row pages-selection">
          <span className="meta">
            {t("pages.selected", {
              count: selected.size.toLocaleString(locale),
            })}
          </span>
          <Button
            variant="quiet-danger"
            onClick={() => confirmUnpublish([...selected])}
          >
            {t("pages.unpublishSelected")}
          </Button>
        </div>
      )}
      {limits &&
        (items.length ? (
          <ul className="collection-list collab-list">
            {items.map((page) => {
              const manageable = !["expired", "deleted"].includes(page.status);
              const url = publishedPageHref(page.url);
              return (
                <li className="pages-list-row" key={page.page_id}>
                  {manageable && (
                    <Checkbox
                      aria-label={t("pages.selectPage", { slug: page.slug })}
                      checked={selected.has(page.page_id)}
                      onChange={({ currentTarget: { checked } }) => {
                        setSelected((current) => {
                          const next = new Set(current);
                          if (checked) next.add(page.page_id);
                          else next.delete(page.page_id);
                          return next;
                        });
                      }}
                    />
                  )}
                  <div className="pages-list-name">
                    <div className="row collab-wrap">
                      {url ? (
                        <a href={url} target="_blank" rel="noreferrer">
                          <bdi>{page.slug}</bdi>
                        </a>
                      ) : (
                        <strong>{page.slug}</strong>
                      )}
                      <Pill
                        tone={
                          page.status === "active"
                            ? "success"
                            : page.status === "projecting" ||
                                page.status === "suspended"
                              ? "warning"
                              : "neutral"
                        }
                      >
                        {t(statusLabels[page.status])}
                      </Pill>
                    </div>
                    <div className="row collab-wrap meta">
                      {t(
                        page.visibility === "public"
                          ? "pages.public"
                          : "pages.private",
                      )}
                      <span aria-hidden="true">·</span>
                      <span>{formatBytes(page.total_bytes, locale)}</span>
                      <span aria-hidden="true">·</span>
                      {page.expires_at ? (
                        <span>
                          {t("pages.expires")} <Time value={page.expires_at} />
                        </span>
                      ) : (
                        t("pages.neverExpires")
                      )}
                    </div>
                  </div>
                  <div className="pages-list-actions row collab-wrap">
                    {url && <CopyPageLink url={url} />}
                    {manageable && (
                      <>
                        <Button
                          variant="quiet"
                          onClick={() => setTarget({ page })}
                        >
                          {t("pages.updateContent")}
                        </Button>
                        <Button variant="quiet" onClick={() => setEdit(page)}>
                          {t("pages.configure")}
                        </Button>
                        {page.visibility === "private" && (
                          <Button
                            variant="quiet"
                            onClick={() => setRotate(page)}
                          >
                            {t("pages.resetPassword")}
                          </Button>
                        )}
                        <Button
                          variant="quiet-danger"
                          onClick={() => confirmUnpublish([page.page_id])}
                        >
                          {t("pages.unpublish")}
                        </Button>
                      </>
                    )}
                  </div>
                </li>
              );
            })}
          </ul>
        ) : (
          <EmptyState
            variant="section"
            title={t("pages.empty")}
            detail={t("pages.emptyDetail")}
          />
        ))}
      {query.hasNextPage && (
        <Button
          disabled={query.isFetchingNextPage}
          onClick={() => void query.fetchNextPage()}
        >
          {t("files.more")}
        </Button>
      )}
      {limits && edit && (
        <ConfigurePageDialog
          scope={scope}
          page={edit}
          limits={limits}
          close={() => setEdit(undefined)}
        />
      )}
      {confirm && (
        <Dialog
          open
          title={t("pages.confirmTitle")}
          close={() => setConfirm(undefined)}
          dismissible={!action.pending}
        >
          <p>
            {t("pages.confirmBody", {
              count: confirm.length.toLocaleString(locale),
            })}
          </p>
          {action.pending && (
            <p className="meta" role="status">
              {t("pages.working")}
            </p>
          )}
          <ErrorState error={action.error} />
          <FormActions>
            <Button
              onClick={() => setConfirm(undefined)}
              disabled={action.pending}
            >
              {t("common.cancel")}
            </Button>
            <Button
              variant="danger"
              disabled={action.pending || !confirm.length}
              onClick={() => submitUnpublish(confirm)}
            >
              {t("pages.unpublish")}
            </Button>
          </FormActions>
        </Dialog>
      )}
    </section>
  );
}

function PageQuotas({
  scope,
  limits,
}: {
  scope: PagesScope;
  limits: PageLimits;
}) {
  const { t, locale } = useLocale();
  const buckets = [limits.counts.public, limits.counts.private];
  const full = buckets.filter(({ current, limit }) => current >= limit);
  return (
    <div className="pages-quota">
      <div className="pages-quota-grid">
        {buckets.map(({ current, limit }, index) => {
          const label = t(index ? "pages.private" : "pages.public");
          return (
            <div className="pages-quota-item" key={index}>
              <div className="row spread">
                <strong>{label}</strong>
                <span className="mono">
                  {current.toLocaleString(locale)} /{" "}
                  {limit.toLocaleString(locale)}
                </span>
              </div>
              <progress
                aria-label={label}
                className={current >= limit ? "pages-quota-full" : undefined}
                max={Math.max(1, limit)}
                value={Math.min(current, Math.max(1, limit))}
              />
            </div>
          );
        })}
      </div>
      {full.length > 0 && (
        <div className="pages-quota-note meta">
          <span>
            {t(
              full.some(({ current }) => current > 0)
                ? "pages.freeCapacity"
                : "pages.countUnavailable",
            )}
          </span>
          <HostedPageLimitAction
            scope={scope}
            limits={limits}
            context="pages_count"
          />
        </div>
      )}
    </div>
  );
}

function ResetPagePassword({
  scope,
  page,
  close,
}: {
  scope: PagesScope;
  page: PageSummary;
  close: () => void;
}) {
  const { t } = useLocale();
  const client = useQueryClient();
  const action = useAction();
  const key = useRef<string>(undefined);
  const [receipt, setReceipt] =
    useState<Awaited<ReturnType<typeof configurePage>>>();
  const [copied, setCopied] = useState(false);
  function reset() {
    void action.run(async () => {
      const result = await configurePage(scope, page.page_id, {
        request_key: (key.current ??= crypto.randomUUID()),
        rotate_password: true,
      });
      setReceipt(result);
      if (result.generated_access)
        setCopied(await copyText(navigator, result.generated_access.share_url));
      void client.invalidateQueries({ queryKey: pagesKey(scope) });
    });
  }
  return (
    <Dialog
      open
      title={t("pages.resetPassword")}
      close={close}
      dismissible={!action.pending}
    >
      {receipt ? (
        <>
          {copied && <p role="status">{t("common.copied")}</p>}
          <PageReceipt receipt={receipt} close={close} />
        </>
      ) : (
        <div className="stack">
          <p>{t("pages.resetConfirm", { slug: page.slug })}</p>
          <ErrorState error={action.error} />
          <FormActions>
            <Button disabled={action.pending} onClick={close}>
              {t("common.cancel")}
            </Button>
            <Button
              disabled={action.pending}
              variant="decision"
              onClick={reset}
            >
              {t("pages.resetAndCopy")}
            </Button>
          </FormActions>
        </div>
      )}
    </Dialog>
  );
}
