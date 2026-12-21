import { isAppleMobile } from "../platform/platform";
import { useStandalone } from "../platform/window-mode";
import { ListPage } from "../components/layout/PageLayout";
import { discussionIdentity } from "../api/discussion-identity";
import { inboxNoticeAnchor } from "../api/inbox-links";
import { WorkBar } from "../shell/WorkBar";
import { ActionMenu } from "../components/ui/ActionMenu";
import { channelsOptions, isDm } from "../api/discussions";
import { codeLabel } from "../i18n/labels";
import { formatDate } from "../i18n/locale";
import { useLocale, type Translate } from "../i18n/provider";
import { noticeIds, visibleNotices } from "../api/inbox-selection";
import { SegmentedControl, SettingsCard, SettingRow } from "../components/ui";
import { useInfiniteQuery, useQuery } from "@tanstack/react-query";
import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { Link, useLocation, useNavigate, useSearchParams } from "react-router";
import {
  useWorkEntry,
  workScroll,
  type InboxSource,
} from "../shell/WorkHistory";
import {
  api,
  ensureOk,
  queryClient,
  required,
  type Schema,
} from "../api/session";
import {
  accessLost,
  inboxApi,
  readable,
  workspaceKey,
  type Scope,
} from "../api/workspace";
import { cardOptions, usePeople } from "../api/boards";
import { changePush, hasPush, pushSupported } from "../api/push";
import {
  Button,
  Dialog,
  EmptyState,
  ErrorState,
  Icon,
  ToggleSwitch,
} from "../components/ui";
import { StatusIcon } from "../components/ui/StatusIcon";
import { useAction } from "../components/ui/action";
import { workspacePath } from "../routes";
import { type WorkspaceProps } from "./Workspace";

const tabs = ["needs_action", "mention", "system", "update", "done"] as const;
const sourceLabels = {
  card: "notice.card",
  channel_message: "notice.message",
  card_comment: "notice.card",
  message: "notice.message",
  channel: "notice.channel",
  workspace: "notice.workspace",
  agent: "notice.agent",
  automation: "notice.automation",
} as const;
const sourceLabel = (source: string) =>
  Object.hasOwn(sourceLabels, source)
    ? sourceLabels[source as keyof typeof sourceLabels]
    : ("notice.unknown" as const);
function noticeTitle(notice: Notice, t: Translate) {
  if (notice.reason === "blocking_gate_opened") return t("notice.decision");
  const detail = codeLabel(t, notice.reason);
  return (
    notice.title ??
    (detail === t("display.unknown")
      ? t(sourceLabel(notice.source_kind))
      : detail)
  );
}
type Tab = (typeof tabs)[number];
type Notice = Schema<"InboxNotice">;
type Group = Schema<"InboxGroup">;
type Action = "read" | "done" | "reopen";
const groupKey = (group: Group, tab: Tab) =>
  `${group.anchor_kind}:${group.anchor_id}:${tab}`;
type RegisterRows = (_group: string, _rows: Notice[] | null) => void;
const alerting = (notice: Notice) => !!notice.gate_id && !notice.resolved_at;
function preferencesKey(account: string) {
  return ["notification-preferences", account];
}
function Preferences({
  account,
  vapid,
  close,
}: {
  close: () => void;
  account: string;
  vapid: string | null | undefined;
}) {
  const { t } = useLocale();
  const standalone = useStandalone();
  const needsHomeScreen = !!vapid && isAppleMobile() && !standalone;
  const supported = !!vapid && !needsHomeScreen && pushSupported();
  const pushKey = ["push", account];
  const status = useQuery({
    queryKey: pushKey,
    queryFn: () => hasPush(account),
    enabled: supported,
  });
  const settings = useQuery({
    queryKey: preferencesKey(account),
    queryFn: async ({ signal }) =>
      required(
        await api.GET("/api/browser/notification-preferences", { signal }),
      ),
  });
  const action = useAction();
  return (
    <Dialog
      open
      close={close}
      title={t("inbox.settings")}
      dismissible={!action.pending}
      kind="compact"
    >
      <SettingsCard
        title={t("inbox.reminders")}
        detail={t(
          supported
            ? "inbox.reminderHelp"
            : needsHomeScreen
              ? "inbox.pushHomeScreen"
              : vapid
                ? "inbox.pushUnsupported"
                : "inbox.pushNotConfigured",
        )}
      >
        {supported && (
          <SettingRow label={t("inbox.push")}>
            <ToggleSwitch
              checked={!!status.data}
              disabled={action.pending || status.isPending}
              onChange={(event) => {
                const enabled = event.currentTarget.checked;
                void action.run(async () => {
                  await changePush(account, vapid, enabled);
                  await status.refetch();
                });
              }}
            />
          </SettingRow>
        )}
        {readable(settings) &&
          tabs
            .filter((tab) => tab !== "done")
            .map((tab) => {
              const key = `push_${tab}` as const;
              return (
                <SettingRow key={tab} label={t(`notice.${tab}`)}>
                  <ToggleSwitch
                    checked={!!settings.data?.[key]}
                    disabled={!supported || action.pending}
                    onChange={(event) => {
                      const checked = event.currentTarget.checked;
                      void action.run(async () => {
                        queryClient.setQueryData(
                          preferencesKey(account),
                          required(
                            await api.PATCH(
                              "/api/browser/notification-preferences",
                              { body: { [key]: checked } },
                            ),
                          ),
                        );
                      });
                    }}
                  />
                </SettingRow>
              );
            })}
        <ErrorState error={settings.error ?? status.error ?? action.error} />
      </SettingsCard>
    </Dialog>
  );
}

function NoticeRows({
  notices,
  summary,
  cardLink,
  open,
}: {
  notices: Notice[];
  summary: string;
  cardLink: (_notice: Notice) => string | null;
  open: (_notice: Notice) => void;
}) {
  const { locale, t } = useLocale();
  return (
    <ul className="notice-list collection-list">
      {notices.map((notice) => {
        const link = cardLink(notice);
        const title = inboxNoticeAnchor(notice).startsWith("#comment-")
          ? t("inbox.viewComment")
          : noticeTitle(notice, t);
        return (
          <li key={notice.id}>
            <span
              className={`notice-dot${alerting(notice) ? " notice-dot--gate" : ""}`}
              data-unread={!notice.read_at || undefined}
              aria-label={
                notice.read_at ? t("common.read") : t("common.unread")
              }
            />
            <div>
              {link ? (
                <Link
                  className="notice-title"
                  id={`inbox-notice-${notice.id}`}
                  to={link}
                  onClick={(event) => {
                    if (
                      !event.metaKey &&
                      !event.ctrlKey &&
                      !event.altKey &&
                      !event.shiftKey
                    ) {
                      event.preventDefault();
                      open(notice);
                    }
                  }}
                >
                  {title}
                </Link>
              ) : (
                <button
                  className="text-button notice-title"
                  id={`inbox-notice-${notice.id}`}
                  type="button"
                  onClick={() => open(notice)}
                >
                  {title}
                </button>
              )}
              {notice.body && notice.body !== summary && <p>{notice.body}</p>}
            </div>
            <time dateTime={notice.created_at}>
              {formatDate(locale, notice.created_at, {
                month: "short",
                day: "numeric",
                hour: "numeric",
                minute: "2-digit",
                second: "2-digit",
              })}
            </time>
          </li>
        );
      })}
    </ul>
  );
}

function AnchorGroup({
  group,
  channelName,
  scope,
  cardLink,
  open,
  change,
  pending,
  register,
  tab,
  expanded,
  toggle,
  restore,
  restoreFocus,
}: {
  group: Group;
  channelName: string | undefined;
  register: RegisterRows;
  tab: Tab;
  scope: Scope;
  cardLink: (_notice: Notice) => string | null;
  open: (_notice: Notice, _noticePage: number) => void;
  restore: InboxSource | undefined;
  restoreFocus: (_target: HTMLElement | null) => void;
  change: (_action: Action, _notices: Notice[]) => void;
  pending: boolean;
  expanded: boolean;
  toggle: () => void;
}) {
  const { t, locale } = useLocale();
  const anchorQuery = useQuery({
    ...cardOptions(scope, group.anchor_id),
    enabled: group.anchor_kind === "card",
  });
  const anchor =
    group.anchor_kind === "card" ? readable(anchorQuery) : undefined;
  const notices = useInfiniteQuery({
    queryKey: workspaceKey(
      scope,
      "inbox",
      "anchor",
      group.anchor_kind,
      group.anchor_id,
      tab,
    ),
    initialPageParam: null as string | null,
    queryFn: async ({ pageParam, signal }) =>
      required(
        await api.GET(`${inboxApi}/notices`, {
          params: {
            path: scope,
            query: {
              anchor_id: group.anchor_id,
              anchor_kind: group.anchor_kind,
              ...(tab === "done" ? {} : { category: tab }),
              done: group.done,
              ...(pageParam ? { cursor: pageParam } : {}),
              limit: 30,
            },
          },
          signal,
        }),
      ),
    getNextPageParam: (last) => last.next_cursor ?? undefined,
    enabled: expanded,
  });
  const pages = notices.data?.pages;
  const accessible =
    !accessLost(notices.error) &&
    !(group.anchor_kind === "card" && accessLost(anchorQuery.error));
  const rows = useMemo(
    () =>
      accessible
        ? expanded
          ? (pages?.flatMap((page) => page.notices) ?? group.notices)
          : group.notices.slice(0, 1)
        : [],
    [accessible, expanded, pages, group.notices],
  );
  const id = groupKey(group, tab);
  useLayoutEffect(() => {
    register(id, rows);
    return () => register(id, null);
  }, [id, rows, register]);
  const latest = rows[0];
  const hasTarget = rows.some(({ id }) => id === restore?.noticeId);
  const shouldRecoverPage = Boolean(
    restore &&
    !hasTarget &&
    notices.hasNextPage &&
    pages &&
    pages.length <= restore.noticePage,
  );
  const { fetchNextPage, isFetching } = notices;
  useEffect(() => {
    if (shouldRecoverPage && !isFetching && !notices.error)
      void fetchNextPage({ cancelRefetch: false });
  }, [shouldRecoverPage, isFetching, fetchNextPage, notices.error, pages]);
  useLayoutEffect(() => {
    if (
      !restore ||
      (expanded && (isFetching || (shouldRecoverPage && !notices.error)))
    )
      return;
    restoreFocus(
      document.getElementById(
        `inbox-notice-${hasTarget ? restore.noticeId : latest?.id}`,
      ),
    );
  }, [
    restore,
    restoreFocus,
    hasTarget,
    latest,
    expanded,
    isFetching,
    shouldRecoverPage,
    notices.error,
  ]);
  const openNotice = (notice: Notice) =>
    open(
      notice,
      Math.max(
        0,
        pages?.findIndex((page) =>
          page.notices.some(({ id }) => id === notice.id),
        ) ?? 0,
      ),
    );
  if (!latest) return null;
  const subject =
    group.anchor_kind === "channel"
      ? (channelName ?? t("notice.channel"))
      : (anchor?.title ?? latest.title ?? t(sourceLabel(group.anchor_kind)));
  const link = cardLink(latest);
  const headline = (
    <>
      <strong>
        {anchor && `#${anchor.card_number} `}
        {subject}
      </strong>
      <span className="inbox-reason" data-alert={alerting(latest) || undefined}>
        {alerting(latest) && <StatusIcon kind="blocked" />}
        <span>{latest.body || noticeTitle(latest, t)}</span>
      </span>
    </>
  );
  const readableRows = rows.filter((notice) => !notice.read_at);
  return (
    <article className="inbox-group">
      <div className="inbox-summary collection-row">
        <span
          className={`notice-dot${alerting(latest) ? " notice-dot--gate" : ""}`}
          data-unread={!latest.read_at || undefined}
          aria-label={t(latest.read_at ? "common.read" : "common.unread")}
        />
        {link ? (
          <Link
            className="inbox-headline"
            id={`inbox-notice-${latest.id}`}
            to={link}
            onClick={(event) => {
              if (
                event.metaKey ||
                event.ctrlKey ||
                event.shiftKey ||
                event.altKey
              )
                return;
              event.preventDefault();
              openNotice(latest);
            }}
          >
            {headline}
          </Link>
        ) : (
          <button
            className="inbox-headline"
            id={`inbox-notice-${latest.id}`}
            type="button"
            onClick={() => openNotice(latest)}
          >
            {headline}
          </button>
        )}
        <time className="inbox-time" dateTime={latest.created_at}>
          {formatDate(locale, latest.created_at, {
            month: "short",
            day: "numeric",
            hour: "numeric",
            minute: "2-digit",
          })}
        </time>
        <div className="row inbox-quick">
          {readableRows.length > 0 && (
            <Button
              variant="quiet"
              size="sm"
              aria-label={t("inbox.markRead")}
              title={t("inbox.markRead")}
              icon={<Icon name="check" />}
              disabled={pending}
              onClick={() => change("read", readableRows)}
            />
          )}
          <Button
            variant="quiet"
            size="sm"
            aria-label={t(
              group.done ? "inbox.reopenShown" : "inbox.doneWithShown",
            )}
            title={t(group.done ? "inbox.reopenShown" : "inbox.doneWithShown")}
            icon={<Icon name={group.done ? "up" : "close"} />}
            disabled={pending}
            onClick={() => change(group.done ? "reopen" : "done", rows)}
          />
          {(group.notices.length > 1 || group.has_more_notices) && (
            <Button
              variant="quiet"
              size="sm"
              aria-label={t(expanded ? "inbox.collapse" : "inbox.expand")}
              title={t(expanded ? "inbox.collapse" : "inbox.expand")}
              aria-expanded={expanded}
              icon={<Icon name={expanded ? "up" : "chevron"} />}
              onClick={toggle}
            />
          )}
        </div>
      </div>
      {expanded && (
        <div className="inbox-expanded">
          <NoticeRows
            notices={rows.slice(1)}
            summary={latest.body || noticeTitle(latest, t)}
            cardLink={cardLink}
            open={openNotice}
          />
          {notices.hasNextPage && (
            <Button
              variant="quiet"
              size="sm"
              disabled={notices.isFetchingNextPage}
              onClick={() => void notices.fetchNextPage()}
            >
              {t("inbox.loadNotices")}
            </Button>
          )}
          <ErrorState
            error={notices.error}
            again={() => void notices.refetch()}
          />
        </div>
      )}
    </article>
  );
}

function PendingGroups() {
  const [visible, setVisible] = useState(false);
  useEffect(() => {
    const timer = window.setTimeout(() => setVisible(true), 150);
    return () => window.clearTimeout(timer);
  }, []);
  if (!visible) return null;
  return [0, 1, 2].map((index) => (
    <div
      className="inbox-group inbox-placeholder"
      aria-hidden="true"
      key={index}
    >
      <div className="inbox-summary collection-row">
        <i className="notice-dot" />
        <span className="inbox-headline">
          <i />
          <i className="inbox-reason" />
        </span>
        <i className="inbox-time" />
        <span className="inbox-quick" />
      </div>
    </div>
  ));
}

function InboxIllustration({ tab }: { tab: Tab }) {
  return tab === "done" ? (
    <svg viewBox="0 0 144 92">
      <rect x="27" y="30" width="90" height="49" rx="7" />
      <rect
        className="guide-panel"
        x="42"
        y="10"
        width="60"
        height="48"
        rx="6"
      />
      <path d="M53 22h21m-21 8h36" />
      <rect x="22" y="39" width="100" height="14" rx="4" />
      <rect
        className="guide-accent"
        x="57"
        y="60"
        width="30"
        height="10"
        rx="3"
      />
    </svg>
  ) : (
    <svg viewBox="0 0 144 92">
      <path
        className="guide-panel"
        d="m20 53 16-32q2-4 7-4h58q5 0 7 4l16 32v18a7 7 0 0 1-7 7H27a7 7 0 0 1-7-7Z"
      />
      <path d="M20 53h30q4 0 5 4l1 3q1 4 5 4h22q4 0 5-4l1-3q1-4 5-4h30" />
      <g
        className={
          tab === "needs_action" ? "guide-accent inbox-check" : "guide-accent"
        }
      >
        <circle cx="72" cy="30" r="21" />
        <path d="m63 30 6 6 12-13" strokeWidth="2" />
      </g>
    </svg>
  );
}

export function Inbox({
  org,
  workspace,
  tenancy,
  account,
  vapid,
}: WorkspaceProps & { account: string; vapid: string | null | undefined }) {
  const { t } = useLocale();
  const [params, setParams] = useSearchParams();
  const tab =
    tabs.find((candidate) => candidate === params.get("tab")) ?? "needs_action";
  const expandedGroups = params.getAll("expanded");
  const where = useLocation();
  const history = useWorkEntry();
  const restored = useRef<string>(undefined);
  const locationKey = useRef<string>(undefined);
  useLayoutEffect(() => {
    locationKey.current = where.key;
    return () => {
      locationKey.current = undefined;
    };
  }, [where.key]);
  const [selected, setSelected] = useState<Notice | null>(null);
  const [failedOpen, setFailedOpen] = useState<{
    notice: Notice;
    source: InboxSource;
  } | null>(null);
  const scope = { org: org.organization_id, workspace: workspace.workspace_id };
  const action = useAction();
  const navigate = useNavigate();
  const query = useInfiniteQuery({
    queryKey: workspaceKey(scope, "inbox", "groups", tab),
    initialPageParam: null as string | null,
    queryFn: async ({ pageParam, signal }) =>
      required(
        await api.GET(inboxApi, {
          params: {
            path: scope,
            query: {
              ...(tab === "done" ? {} : { category: tab }),
              done: tab === "done",
              ...(pageParam ? { cursor: pageParam } : {}),
            },
          },
          signal,
        }),
      ),
    getNextPageParam: (last) => last.next_cursor ?? undefined,
  });
  const groupPages = readable(query)?.pages;
  const groups = groupPages?.flatMap((page) => page.groups);
  const restore =
    history?.restore?.kind === "inbox" ? history.restore : undefined;
  const hasGroup = groups?.some(
    (group) => groupKey(group, tab) === restore?.group,
  );
  const shouldRecoverGroup = Boolean(
    restore &&
    !hasGroup &&
    query.hasNextPage &&
    groupPages &&
    groupPages.length <= restore.groupPage,
  );
  const { fetchNextPage, isFetching } = query;
  useEffect(() => {
    if (shouldRecoverGroup && !isFetching && !query.error)
      void fetchNextPage({ cancelRefetch: false });
  }, [shouldRecoverGroup, isFetching, fetchNextPage, query.error, groupPages]);
  const channels = useQuery(channelsOptions(scope));
  const people = usePeople(scope);
  const channelIndex = new Map(
    readable(channels)?.map((channel) => [channel.id, channel]),
  );
  const channelName = (group: Group) => {
    if (group.anchor_kind !== "channel") return;
    const channel = channelIndex.get(group.anchor_id);
    if (!channel) return;
    return isDm(channel.kind)
      ? discussionIdentity(channel, account, people, t, t("notice.channel"))
          .name
      : channel.name
        ? `#${channel.name}`
        : undefined;
  };
  const [preferencesOpen, setPreferencesOpen] = useState(false);
  const cardLink = (notice: Notice) => {
    if (notice.anchor_kind === "card") {
      return `${workspacePath(tenancy, org, workspace, "cards")}/${notice.anchor_id}${inboxNoticeAnchor(notice)}`;
    }
    if (notice.anchor_kind === "channel") {
      const channel = channelIndex.get(notice.anchor_id);
      const base = workspacePath(
        tenancy,
        org,
        workspace,
        channel && isDm(channel.kind) ? "dms" : "channels",
      );
      return `${base}/${notice.anchor_id}${inboxNoticeAnchor(notice)}`;
    }
    return null;
  };
  async function mutate(kind: Action, notices: Notice[]) {
    const ids = noticeIds(notices);
    for (let i = 0; i < ids.length; i += 100)
      ensureOk(
        (
          await api.POST(`${inboxApi}/${kind}`, {
            params: { path: scope },
            body: { notification_ids: ids.slice(i, i + 100) },
          })
        ).response,
      );
    await queryClient.invalidateQueries({
      queryKey: workspaceKey(scope, "inbox"),
    });
  }
  function open(notice: Notice, source: InboxSource) {
    setFailedOpen(null);
    void action.run(async () => {
      try {
        if (!notice.read_at) await mutate("read", [notice]);
      } catch (error) {
        setFailedOpen({ notice, source });
        throw error;
      }
      if (locationKey.current !== where.key) return;
      const link = cardLink(notice);
      if (link) {
        if (history) history.open(link, source);
        else void navigate(link);
      } else setSelected(notice);
    });
  }
  const [visibleGroups, setVisibleGroups] = useState<
    ReadonlyMap<string, Notice[]>
  >(() => new Map());
  const register = useCallback<RegisterRows>((key, rows) => {
    setVisibleGroups((current) => {
      const next = new Map(current);
      if (rows) next.set(key, rows);
      else next.delete(key);
      return next;
    });
  }, []);
  const restoreFocus = useCallback(
    (target: HTMLElement | null) => {
      if (!restore || restored.current === where.key) return;
      const scroll = workScroll();
      if (!scroll) return;
      restored.current = where.key;
      scroll.scrollTop = restore.scrollTop;
      target?.focus({ preventScroll: true });
      target?.scrollIntoView({ block: "nearest", inline: "nearest" });
    },
    [restore, where.key],
  );
  useLayoutEffect(() => {
    if (!hasGroup && !isFetching && (!shouldRecoverGroup || query.error))
      restoreFocus(null);
  }, [hasGroup, isFetching, shouldRecoverGroup, query.error, restoreFocus]);
  const shown = visibleNotices(
    groups?.map((group) => groupKey(group, tab)) ?? [],
    visibleGroups,
  );
  const unreadShown = shown.filter((notice) => !notice.read_at);
  return (
    <ListPage className="product-page inbox-page">
      <WorkBar>
        <Button
          variant="quiet"
          size="sm"
          icon={<Icon name="settings" />}
          aria-label={t("inbox.settings")}
          title={t("inbox.settings")}
          onClick={() => setPreferencesOpen(true)}
        />
        <ActionMenu label={t("common.moreActions")}>
          <Button
            variant="quiet"
            disabled={action.pending || !unreadShown.length}
            onClick={() => void action.run(() => mutate("read", unreadShown))}
          >
            {t("inbox.markShown", { count: unreadShown.length })}
          </Button>
          <Button
            variant="quiet"
            disabled={action.pending || !shown.length}
            onClick={() =>
              void action.run(() =>
                mutate(tab === "done" ? "reopen" : "done", shown),
              )
            }
          >
            {t(tab === "done" ? "inbox.reopenCount" : "inbox.doneCount", {
              count: shown.length,
            })}
          </Button>
        </ActionMenu>
      </WorkBar>
      <SegmentedControl
        label={t("inbox.categories")}
        value={tab}
        options={tabs.map((value) => ({
          value,
          label: t(`notice.${value}`),
        }))}
        onChange={(entry) => {
          setParams(entry === "needs_action" ? {} : { tab: entry }, {
            replace: true,
          });
          setSelected(null);
          setFailedOpen(null);
        }}
      />
      {preferencesOpen && (
        <Preferences
          account={account}
          vapid={vapid}
          close={() => setPreferencesOpen(false)}
        />
      )}
      <ErrorState
        error={query.error ?? action.error}
        {...(query.error
          ? { again: () => void query.refetch() }
          : failedOpen
            ? { again: () => open(failedOpen.notice, failedOpen.source) }
            : {})}
      />
      {query.isPending && (
        <span role="status" className="sr-only">
          {t("common.loading")}
        </span>
      )}
      {query.isSuccess && !action.error && groups?.length === 0 && (
        <EmptyState
          illustration={<InboxIllustration tab={tab} />}
          title={
            tab === "done"
              ? t("inbox.nothingMarkedDone")
              : t("inbox.youReAllCaughtUp")
          }
          detail={
            tab === "done"
              ? t("inbox.noticesYouMarkDoneWillAppearHere")
              : t("notice.emptyHelp")
          }
        />
      )}
      {selected && !accessLost(query.error) && (
        <section className="inbox-selection">
          <h2>{noticeTitle(selected, t)}</h2>
          <p>{selected.body}</p>
          <Button variant="quiet" onClick={() => setSelected(null)}>
            {t("inbox.close")}
          </Button>
        </section>
      )}
      <div className="inbox-groups" aria-busy={query.isPending}>
        {query.isPending && <PendingGroups key={tab} />}
        {groups?.map((group) => (
          <AnchorGroup
            key={groupKey(group, tab)}
            register={register}
            tab={tab}
            scope={scope}
            group={group}
            channelName={channelName(group)}
            cardLink={cardLink}
            restore={
              restore?.group === groupKey(group, tab) ? restore : undefined
            }
            restoreFocus={restoreFocus}
            open={(notice, noticePage) =>
              open(notice, {
                kind: "inbox",
                noticeId: notice.id,
                group: groupKey(group, tab),
                groupPage: Math.max(
                  0,
                  groupPages?.findIndex((page) =>
                    page.groups.includes(group),
                  ) ?? 0,
                ),
                noticePage,
              })
            }
            pending={action.pending}
            expanded={expandedGroups.includes(groupKey(group, tab))}
            toggle={() => {
              const key = groupKey(group, tab);
              const next = new URLSearchParams(params);
              if (expandedGroups.includes(key)) next.delete("expanded", key);
              else next.append("expanded", key);
              setParams(next, { replace: true });
            }}
            change={(kind, notices) => {
              setFailedOpen(null);
              void action.run(() => mutate(kind, notices));
            }}
          />
        ))}
      </div>
      {query.hasNextPage && (
        <Button
          disabled={query.isFetchingNextPage}
          onClick={() => void query.fetchNextPage()}
        >
          {t("inbox.loadGroups")}
        </Button>
      )}
    </ListPage>
  );
}
