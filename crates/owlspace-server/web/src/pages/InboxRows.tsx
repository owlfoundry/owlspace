import { useInfiniteQuery } from "@tanstack/react-query";
import {
  useEffect,
  useId,
  useLayoutEffect,
  useMemo,
  type ReactNode,
} from "react";
import { Link } from "react-router";
import {
  alerting,
  noticeActions,
  noticeShortcut,
  resolvedGate,
  type Category,
  type InboxAction,
  type Notice,
} from "../api/inbox-view";
import { api, required, type Schema } from "../api/session";
import {
  accessLost,
  inboxApi,
  readable,
  workspaceKey,
  type Scope,
} from "../api/workspace";
import { Button, ErrorState, Icon } from "../components/ui";
import { ActionMenu } from "../components/ui/ActionMenu";
import { StatusIcon } from "../components/ui/StatusIcon";
import { codeLabel } from "../i18n/labels";
import { formatDate } from "../i18n/locale";
import { useLocale, type Translate } from "../i18n/provider";
import type { InboxSource } from "../shell/WorkHistory";

export type SectionKey = Category | "done";
export type Group = {
  category: SectionKey;
  head: Notice;
  total: number;
  unread: number | undefined;
  more: boolean;
  preview?: Notice[];
  cardTitle?: string | null | undefined;
  cardNumber?: number | null | undefined;
};
export type Reading = {
  group: Group;
  notice: Notice;
  groupIndex: number;
  childIndex: number;
};
export const groupKey = (group: Group) =>
  `${group.head.anchor_kind}:${group.head.anchor_id}:${group.category}`;
export const noticeFocusId = (id: string) => `inbox-notice-${id}`;

export function activeGroup(group: Schema<"InboxSectionGroup">): Group {
  return {
    category: group.category,
    head: group.latest_notice,
    total: group.total_notices,
    unread: group.unread_notices,
    more: false,
    cardTitle: group.card_title,
    cardNumber: group.card_number,
  };
}

export function archiveGroup(group: Schema<"InboxGroup">): Group {
  return {
    category: "done",
    head: group.notices[0]!,
    total: group.notices.length,
    unread: undefined,
    more: group.has_more_notices,
    preview: group.notices,
    cardTitle: group.card_title,
    cardNumber: group.card_number,
  };
}

const sourceLabels = {
  card: "notice.card",
  card_comment: "notice.card",
  channel: "notice.channel",
  channel_message: "notice.message",
  message: "notice.message",
  workspace: "notice.workspace",
  agent: "notice.agent",
  automation: "notice.automation",
  schedule_run: "notice.automation",
  trigger_run: "notice.automation",
  schedule: "notice.automation",
} as const;

function noticeReason(notice: Notice, t: Translate) {
  if (alerting(notice)) return t("inbox.awaitingDecision");
  if (resolvedGate(notice)) return t("inbox.decisionEnded");
  const label = codeLabel(t, notice.reason);
  return label === t("display.unknown") ? undefined : label;
}

function sourceLabel(notice: Notice, t: Translate) {
  const source = sourceLabels[notice.anchor_kind as keyof typeof sourceLabels];
  return t(source ?? "notice.unknown");
}

const actionLabel = {
  read: "inbox.markRead",
  done: "inbox.archiveNotice",
  reopen: "inbox.moveToInbox",
} as const;
const actionIcon = {
  read: "mailOpen",
  done: "archive",
  reopen: "undo",
} as const;

export type RowsController = {
  scope: Scope;
  unreadOnly: boolean;
  pending: boolean;
  preferencesOpen: boolean;
  reading: Reading | null;
  failure: { id: string; error: unknown; retry: () => void } | null;
  link: (_notice: Notice) => string | null;
  toggleGroup: (_group: string) => void;
  closeReading: () => void;
  open: (_item: Reading, _source: InboxSource, _navigate: boolean) => void;
  change: (_action: InboxAction, _notice: Notice) => void;
  register: (
    _key: string,
    _category: SectionKey,
    _notices: Notice[] | null,
  ) => void;
  restoreFocus: (_target: HTMLElement | null, _keepGroupOpen?: boolean) => void;
};

function RowTime({ notice, full = false }: { notice: Notice; full?: boolean }) {
  const { locale } = useLocale();
  const date = new Date(notice.created_at);
  const exact = formatDate(locale, notice.created_at, {
    dateStyle: "long",
    timeStyle: "medium",
  });
  const relative =
    date.toDateString() === new Date().toDateString()
      ? ({ hour: "2-digit", minute: "2-digit", hourCycle: "h23" } as const)
      : ({ month: "short", day: "numeric" } as const);
  return (
    <time className="inbox-time" dateTime={notice.created_at} title={exact}>
      {full ? exact : formatDate(locale, notice.created_at, relative)}
    </time>
  );
}

function SourceMark({ notice }: { notice: Notice }) {
  const source = sourceLabels[notice.anchor_kind as keyof typeof sourceLabels];
  return (
    <span className="inbox-source" aria-hidden="true">
      {alerting(notice) ? (
        <StatusIcon kind="blocked" />
      ) : (
        <Icon
          name={
            notice.anchor_kind === "card"
              ? "cards"
              : notice.anchor_kind === "channel"
                ? "chat"
                : source === "notice.automation"
                  ? "sliders"
                  : notice.source_kind === "agent"
                    ? "bot"
                    : "inbox"
          }
        />
      )}
    </span>
  );
}

function NoticeRow({
  group,
  notice,
  groupIndex,
  groupPage,
  childIndex,
  noticePage,
  subject,
  controller,
  children,
}: {
  group: Group;
  notice: Notice;
  groupIndex: number;
  groupPage: number;
  childIndex: number;
  noticePage: number;
  subject?: ReactNode;
  controller: RowsController;
  children?: ReactNode;
}) {
  const { t } = useLocale();
  const detailId = useId();
  const archived = group.category === "done";
  const activeGate = alerting(notice);
  const child = childIndex >= 0;
  const retry =
    controller.failure?.id === notice.id ? controller.failure : null;
  const isReading = controller.reading?.notice.id === notice.id;
  const link = controller.link(notice);
  const source: InboxSource = {
    kind: "inbox",
    group: groupKey(group),
    noticeId: notice.id,
    groupPage,
    noticePage,
  };
  const open = (follow = true) =>
    controller.open({ group, notice, groupIndex, childIndex }, source, follow);
  const reason = noticeReason(notice, t);
  const title = notice.title || reason || sourceLabel(notice, t);
  const headlineText = child
    ? title
    : (group.cardTitle ?? (typeof subject === "string" ? subject : title));
  const summary =
    activeGate || resolvedGate(notice)
      ? reason
      : [notice.body, notice.title, reason].find(
          (text) => text && text !== headlineText,
        );
  const actions = noticeActions(notice, archived);
  const primary =
    activeGate && link
      ? "decision"
      : archived && actions.includes("reopen")
        ? "reopen"
        : !archived
          ? actions[0]
          : undefined;
  const actionButton = (kind: InboxAction, className?: string) => (
    <Button
      key={kind}
      className={className}
      size="sm"
      variant="quiet"
      icon={<Icon name={actionIcon[kind]} />}
      disabled={controller.pending}
      onClick={() => controller.change(kind, notice)}
    >
      {t(actionLabel[kind])}
    </Button>
  );
  const content = (
    <>
      <strong>{child ? title : (subject ?? title)}</strong>
      {summary && <span className="inbox-reason">{summary}</span>}
    </>
  );
  const headlineProps = {
    className: "inbox-headline",
    id: noticeFocusId(notice.id),
    "data-inbox-headline": true,
    onKeyDown: (event: React.KeyboardEvent<HTMLElement>) => {
      if (
        event.altKey ||
        event.ctrlKey ||
        event.metaKey ||
        event.shiftKey ||
        event.defaultPrevented ||
        controller.preferencesOpen
      )
        return;
      const action = noticeShortcut(event.key, notice, archived);
      if (action) {
        event.preventDefault();
        if (!controller.pending) controller.change(action, notice);
      } else if (["j", "k", "ArrowDown", "ArrowUp"].includes(event.key)) {
        const list = event.currentTarget.closest("[data-inbox-list]");
        const titles = Array.from(
          list?.querySelectorAll<HTMLElement>("[data-inbox-headline]") ?? [],
        );
        const index = titles.indexOf(event.currentTarget);
        const next =
          event.key === "j" || event.key === "ArrowDown"
            ? index + 1
            : index - 1;
        if (titles[next]) {
          event.preventDefault();
          titles[next].focus();
        }
      }
    },
  };
  return (
    <div
      className="inbox-entry"
      data-inbox-row={notice.id}
      onKeyDown={(event) => {
        if (event.key === "Escape" && isReading) {
          event.stopPropagation();
          controller.closeReading();
        }
      }}
    >
      <div
        className="inbox-summary"
        data-unread={!notice.read_at || undefined}
        data-gate={activeGate || undefined}
      >
        <span
          className="inbox-dot"
          aria-label={t(notice.read_at ? "common.read" : "common.unread")}
          role="img"
        />
        {!child && <SourceMark notice={notice} />}
        {link ? (
          <Link
            {...headlineProps}
            to={link}
            onClick={(event) => {
              if (
                event.metaKey ||
                event.ctrlKey ||
                event.altKey ||
                event.shiftKey
              ) {
                open(false);
                return;
              }
              event.preventDefault();
              open();
            }}
            onAuxClick={(event) => {
              if (event.button === 1) open(false);
            }}
          >
            {content}
          </Link>
        ) : (
          <button
            {...headlineProps}
            type="button"
            aria-expanded={isReading}
            aria-controls={isReading ? detailId : undefined}
            onClick={() => open()}
          >
            {content}
          </button>
        )}
        <RowTime notice={notice} />
        <div className="inbox-row-actions">
          {children}
          {!child &&
            (primary === "decision" ? (
              <Link
                className="button button--quiet button--sm inbox-primary inbox-decision"
                to={link!}
                onClick={(event) => {
                  if (
                    event.metaKey ||
                    event.ctrlKey ||
                    event.altKey ||
                    event.shiftKey
                  ) {
                    open(false);
                    return;
                  }
                  event.preventDefault();
                  open();
                }}
                onAuxClick={(event) => {
                  if (event.button === 1) open(false);
                }}
              >
                {t("inbox.viewDecision")}
              </Link>
            ) : (
              primary && actionButton(primary, "inbox-primary")
            ))}
          {(actions.length > 0 || (primary === "decision" && link)) && (
            <ActionMenu label={t("inbox.noticeActions")}>
              {primary === "decision" && link && (
                <Button
                  variant="quiet"
                  icon={<StatusIcon kind="blocked" />}
                  onClick={() => open()}
                >
                  {t("inbox.viewDecision")}
                </Button>
              )}
              {actions.map((kind) => actionButton(kind))}
            </ActionMenu>
          )}
        </div>
      </div>
      {retry && (
        <div className="inbox-inline-error">
          <ErrorState error={retry.error} again={retry.retry} />
        </div>
      )}
      {isReading && (
        <div
          id={detailId}
          className="inbox-detail"
          role="region"
          aria-label={t("inbox.noticeDetails")}
        >
          <RowTime notice={notice} full />
          <p>{notice.body || notice.title || reason || title}</p>
          <div className="inbox-detail-actions">
            {actions.map((kind) => actionButton(kind))}
            <Button size="sm" variant="quiet" onClick={controller.closeReading}>
              {t("inbox.collapse")}
            </Button>
          </div>
        </div>
      )}
    </div>
  );
}

export function InboxGroupRow({
  group,
  index,
  groupPage,
  channelName,
  expanded,
  restore,
  controller,
}: {
  group: Group;
  index: number;
  groupPage: number;
  channelName?: string | undefined;
  expanded: boolean;
  restore?: InboxSource | undefined;
  controller: RowsController;
}) {
  const { t } = useLocale();
  const groupId = useId();
  const id = groupKey(group);
  const { scope, unreadOnly, register, reading, restoreFocus } = controller;
  const anchoredReading =
    unreadOnly && reading && groupKey(reading.group) === id ? reading : null;
  const requiredByRestore = !!restore && restore.noticeId !== group.head.id;
  const open = expanded || requiredByRestore;
  const anchor = group.head;
  const query = useInfiniteQuery({
    queryKey: workspaceKey(scope, "inbox", "anchor", id, unreadOnly),
    initialPageParam: null as string | null,
    queryFn: async ({ pageParam, signal }) =>
      required(
        await api.GET(`${inboxApi}/notices`, {
          params: {
            path: scope,
            query: {
              anchor_id: anchor.anchor_id,
              anchor_kind: anchor.anchor_kind,
              ...(group.category === "done"
                ? { done: true }
                : { category: group.category, unread_only: unreadOnly }),
              ...(pageParam ? { cursor: pageParam } : {}),
              limit: 30,
            },
          },
          signal,
        }),
      ),
    getNextPageParam: (page) => page.next_cursor ?? undefined,
    enabled: open,
  });
  const lost = open && accessLost(query.error);
  const pages = readable(query)?.pages;
  const head =
    anchoredReading?.childIndex === -1 ? anchoredReading.notice : group.head;
  const shown = useMemo(() => {
    if (lost) return [];
    if (!open && !anchoredReading) return [head];
    const unique = new Map<string, Notice>();
    for (const notice of pages?.flatMap((page) => page.notices) ??
      group.preview ??
      []) {
      if (notice.id !== head.id) unique.set(notice.id, notice);
    }
    const children = open ? [...unique.values()] : [];
    if (anchoredReading && anchoredReading.childIndex >= 0) {
      const index = children.findIndex(
        ({ id }) => id === anchoredReading.notice.id,
      );
      if (index >= 0) children[index] = anchoredReading.notice;
      else
        children.splice(anchoredReading.childIndex, 0, anchoredReading.notice);
    }
    return [head, ...children];
  }, [anchoredReading, group.preview, head, lost, open, pages]);
  useLayoutEffect(() => {
    register(id, group.category, shown);
    return () => register(id, group.category, null);
  }, [group.category, id, register, shown]);
  const { fetchNextPage, isFetching, hasNextPage, error } = query;
  const target = restore && shown.find(({ id }) => id === restore.noticeId);
  const shouldRecover =
    !!restore &&
    !target &&
    hasNextPage &&
    !!pages &&
    pages.length <= restore.noticePage;
  useEffect(() => {
    if (shouldRecover && !isFetching && !error)
      void fetchNextPage({ cancelRefetch: false });
  }, [shouldRecover, isFetching, error, fetchNextPage]);
  useLayoutEffect(() => {
    if (
      target ||
      (restore &&
        !isFetching &&
        (!requiredByRestore || pages || error) &&
        (!shouldRecover || error))
    ) {
      restoreFocus(
        document.getElementById(noticeFocusId(target?.id ?? head.id)),
        !!target && target.id !== head.id,
      );
    }
  }, [
    target,
    restore,
    isFetching,
    requiredByRestore,
    pages,
    shouldRecover,
    error,
    head.id,
    restoreFocus,
  ]);
  if (lost) return null;
  const subject = group.cardTitle ? (
    <>
      {group.cardNumber && (
        <span className="inbox-card-number">#{group.cardNumber} </span>
      )}
      {group.cardTitle}
    </>
  ) : (
    channelName
  );
  const count = group.more ? `${group.total}+` : group.total;
  return (
    <article className="inbox-group">
      <NoticeRow
        group={group}
        notice={head}
        groupIndex={index}
        groupPage={groupPage}
        childIndex={-1}
        noticePage={0}
        subject={subject}
        controller={controller}
      >
        {(group.total > 1 || group.more || open) && (
          <button
            type="button"
            className="inbox-group-toggle"
            aria-expanded={open}
            aria-controls={open ? groupId : undefined}
            aria-label={t(
              group.unread ? "inbox.groupCountUnread" : "inbox.groupCount",
              { count, unread: group.unread ?? 0 },
            )}
            onClick={() => controller.toggleGroup(id)}
          >
            <span className="inbox-count-lg">
              {t(group.unread ? "inbox.groupCountUnread" : "inbox.groupCount", {
                count,
                unread: group.unread ?? 0,
              })}
            </span>
            <span className="inbox-count-sm" aria-hidden="true">
              {count}
              {group.unread ? (
                <span className="inbox-count-unread">·{group.unread}</span>
              ) : null}
            </span>
            <Icon name="chevron" />
          </button>
        )}
      </NoticeRow>
      {(open || (anchoredReading && anchoredReading.childIndex >= 0)) && (
        <div
          id={groupId}
          className="inbox-children"
          aria-busy={open && query.isPending}
        >
          {shown.slice(1).map((notice, childIndex) => (
            <NoticeRow
              key={notice.id}
              group={group}
              notice={notice}
              groupIndex={index}
              groupPage={groupPage}
              childIndex={childIndex}
              noticePage={Math.max(
                0,
                pages?.findIndex((page) =>
                  page.notices.some(({ id }) => id === notice.id),
                ) ?? 0,
              )}
              controller={controller}
            />
          ))}
          {query.hasNextPage && (
            <Button
              size="sm"
              variant="quiet"
              pending={query.isFetchingNextPage}
              onClick={() => void query.fetchNextPage()}
            >
              {t("inbox.loadNotices")}
            </Button>
          )}
          <ErrorState error={query.error} again={() => void query.refetch()} />
        </div>
      )}
    </article>
  );
}
