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
import { SurfaceSkeleton } from "../components/ui/Loading";
import { noticeIds, visibleNotices } from "../api/inbox-selection";
import { SegmentedControl, SettingsCard, SettingRow } from "../components/ui";
import { useInfiniteQuery, useQuery } from "@tanstack/react-query";
import { useCallback, useLayoutEffect, useMemo, useState } from "react";
import { Link, useNavigate } from "react-router";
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
  cardLink,
  open,
}: {
  notices: Notice[];
  cardLink: (_notice: Notice) => string | null;
  open: (_notice: Notice) => void;
}) {
  const { locale, t } = useLocale();
  return (
    <ul className="notice-list collection-list">
      {notices.map((notice) => {
        const link = cardLink(notice);
        const title = noticeTitle(notice, t);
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
                  type="button"
                  onClick={() => open(notice)}
                >
                  {title}
                </button>
              )}
              {notice.body && <p>{notice.body}</p>}
            </div>
            <time dateTime={notice.created_at}>
              {formatDate(locale, notice.created_at, {
                month: "short",
                day: "numeric",
                hour: "numeric",
                minute: "2-digit",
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
}: {
  group: Group;
  channelName: string | undefined;
  register: RegisterRows;
  tab: Tab;
  scope: Scope;
  cardLink: (_notice: Notice) => string | null;
  open: (_notice: Notice) => void;
  change: (_action: Action, _notices: Notice[]) => void;
  pending: boolean;
}) {
  const { t, locale } = useLocale();
  const [expanded, setExpanded] = useState(false);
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
              open(latest);
            }}
          >
            {headline}
          </Link>
        ) : (
          <button
            className="inbox-headline"
            type="button"
            onClick={() => open(latest)}
          >
            {headline}
          </button>
        )}
        <time dateTime={latest.created_at}>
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
              onClick={() => setExpanded(!expanded)}
            />
          )}
        </div>
      </div>
      {expanded && (
        <div className="inbox-expanded">
          <NoticeRows notices={rows.slice(1)} cardLink={cardLink} open={open} />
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
          <ErrorState error={notices.error} />
        </div>
      )}
    </article>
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
  const [tab, setTab] = useState<Tab>("needs_action");
  const [selected, setSelected] = useState<Notice | null>(null);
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
  const groups = readable(query)?.pages.flatMap((page) => page.groups);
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
  function open(notice: Notice) {
    void action.run(async () => {
      if (!notice.read_at) await mutate("read", [notice]);
      const link = cardLink(notice);
      if (link) navigate(link);
      else setSelected(notice);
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
          setTab(entry);
          setSelected(null);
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
        {...(query.error ? { again: () => void query.refetch() } : {})}
      />
      {query.isPending && <SurfaceSkeleton kind="list" />}
      {groups?.length === 0 && (
        <EmptyState
          icon="inbox"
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
      <div className="inbox-groups">
        {groups?.map((group) => (
          <AnchorGroup
            key={groupKey(group, tab)}
            register={register}
            tab={tab}
            scope={scope}
            group={group}
            channelName={channelName(group)}
            cardLink={cardLink}
            open={open}
            pending={action.pending}
            change={(kind, notices) =>
              void action.run(() => mutate(kind, notices))
            }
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
