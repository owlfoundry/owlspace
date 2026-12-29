import { useInfiniteQuery, useQuery } from "@tanstack/react-query";
import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { useLocation, useNavigate, useSearchParams } from "react-router";
import { discussionIdentity } from "../api/discussion-identity";
import { channelsOptions, isDm } from "../api/discussions";
import { inboxNoticeAnchor } from "../api/inbox-links";
import { noticeIds } from "../api/inbox-selection";
import {
  defaultSectionOpen,
  inboxCategories,
  inboxView,
  resolvedGate,
  type Category,
  type InboxAction,
  type Notice,
} from "../api/inbox-view";
import { usePeople } from "../api/boards";
import {
  api,
  ensureOk,
  queryClient,
  required,
  type Schema,
} from "../api/session";
import { accessLost, inboxApi, readable, workspaceKey } from "../api/workspace";
import { ListPage } from "../components/layout/PageLayout";
import {
  Button,
  EmptyState,
  ErrorState,
  Icon,
  SegmentedControl,
} from "../components/ui";
import { useAction } from "../components/ui/action";
import { ActionMenu } from "../components/ui/ActionMenu";
import { StatusIcon } from "../components/ui/StatusIcon";
import { useLocale } from "../i18n/provider";
import { workspacePath } from "../routes";
import { WorkBar } from "../shell/WorkBar";
import {
  useWorkEntry,
  workScroll,
  type InboxSource,
} from "../shell/WorkHistory";
import { InboxPreferences } from "./InboxPreferences";
import {
  activeGroup,
  archiveGroup,
  groupKey,
  InboxGroupRow,
  noticeFocusId,
  type Group,
  type Reading,
  type RowsController,
  type SectionKey,
} from "./InboxRows";
import type { WorkspaceProps } from "./Workspace";

type Section = Schema<"InboxSection">;
type Entry = { group: Group; page: number };
const sectionTitleId = (category: SectionKey) => `inbox-section-${category}`;
const sectionIcons = {
  mention: "mention",
  system: "sliders",
  update: "clock",
} as const;

function withReading(
  entries: Entry[],
  reading: Reading | null,
  category: SectionKey,
) {
  if (
    !reading ||
    reading.group.category !== category ||
    entries.some(({ group }) => groupKey(group) === groupKey(reading.group))
  )
    return entries;
  const result = [...entries];
  result.splice(reading.groupIndex, 0, { group: reading.group, page: 0 });
  return result;
}

function InboxSectionView({
  section,
  wide,
  first,
  override,
  toggle,
  expanded,
  controller,
  restore,
  visible,
  bulk,
  channelName,
}: {
  section: Section;
  wide: boolean;
  first: boolean;
  override: boolean | undefined;
  toggle: (_open: boolean) => void;
  expanded: readonly string[];
  controller: RowsController;
  restore?: InboxSource | undefined;
  visible: Notice[];
  bulk: (_action: InboxAction, _notices: Notice[]) => void;
  channelName: (_notice: Notice) => string | undefined;
}) {
  const { t } = useLocale();
  const { category } = section;
  const { scope, unreadOnly, reading, restoreFocus } = controller;
  const [initial] = useState({ hasUnread: section.unread_groups > 0, first });
  const open =
    override ?? defaultSectionOpen(category, { ...initial, unreadOnly, wide });
  const restoringTail = (restore?.groupPage ?? 0) > 0;
  const [started, setStarted] = useState(restoringTail);
  useLayoutEffect(() => {
    if (restoringTail) setStarted(true);
  }, [restoringTail]);
  const firstCursor = section.next_cursor ?? null;
  const tail = useInfiniteQuery({
    queryKey: workspaceKey(
      scope,
      "inbox",
      "section-pages",
      category,
      unreadOnly,
      firstCursor,
    ),
    initialPageParam: firstCursor,
    queryFn: async ({ pageParam, signal }) => {
      const response = required(
        await api.GET(`${inboxApi}/sections`, {
          params: {
            path: scope,
            query: { category, cursor: pageParam!, unread_only: unreadOnly },
          },
          signal,
        }),
      );
      return response.sections[0]!;
    },
    getNextPageParam: (page) => page.next_cursor ?? undefined,
    enabled: !!firstCursor && (started || restoringTail),
  });
  const pages = [section, ...(readable(tail)?.pages ?? [])];
  const byGroup = new Map<string, Entry>();
  pages.forEach((page, index) => {
    for (const item of page.groups) {
      const group = activeGroup(item);
      const key = groupKey(group);
      if (!byGroup.has(key)) byGroup.set(key, { group, page: index });
    }
  });
  const entries = withReading(
    [...byGroup.values()],
    unreadOnly ? reading : null,
    category,
  );
  const hasRestore =
    restore && entries.some(({ group }) => groupKey(group) === restore.group);
  const { error, isFetching, hasNextPage, fetchNextPage } = tail;
  const recover =
    !!restore &&
    !hasRestore &&
    hasNextPage &&
    pages.length <= restore.groupPage;
  useEffect(() => {
    if (recover && !isFetching && !error)
      void fetchNextPage({ cancelRefetch: false });
  }, [recover, isFetching, error, fetchNextPage]);
  useLayoutEffect(() => {
    if (restore && !hasRestore && !isFetching && !recover)
      restoreFocus(document.getElementById(sectionTitleId(category)));
  }, [restore, hasRestore, isFetching, recover, category, restoreFocus]);
  const canLoadMore = firstCursor && (pages.length === 1 || hasNextPage);
  const unread = visible.filter((notice) => !notice.read_at);
  return (
    <section
      className="inbox-section"
      aria-labelledby={sectionTitleId(category)}
      data-inbox-section={category}
    >
      <header className="inbox-section-bar">
        <h2>
          <button
            className="inbox-section-toggle"
            type="button"
            id={sectionTitleId(category)}
            aria-expanded={open}
            aria-controls={open ? `inbox-section-body-${category}` : undefined}
            onClick={() => toggle(!open)}
          >
            <span className="inbox-section-mark">
              {category === "needs_action" ? (
                <StatusIcon kind="blocked" />
              ) : (
                <Icon name={sectionIcons[category]} />
              )}
            </span>
            <span className="inbox-section-title">
              {t(
                category === "mention"
                  ? "inbox.mentionsAndMessages"
                  : `notice.${category}`,
              )}
            </span>
            <span className="inbox-section-count">
              {t(
                section.unread_groups
                  ? "inbox.sectionCountUnread"
                  : "inbox.sectionCount",
                { count: section.total_groups, unread: section.unread_groups },
              )}
            </span>
            <Icon name="chevron" className="inbox-fold" />
          </button>
        </h2>
        <ActionMenu label={t("inbox.sectionActions")}>
          {unread.length > 0 && (
            <Button
              variant="quiet"
              icon={<Icon name="mailOpen" />}
              disabled={controller.pending}
              onClick={() => bulk("read", unread)}
            >
              {t("inbox.markSectionShown", { count: unread.length })}
            </Button>
          )}
          {visible.length > 0 ? (
            <Button
              variant="quiet"
              icon={<Icon name="archive" />}
              disabled={controller.pending}
              onClick={() => bulk("done", visible)}
            >
              {t("inbox.archiveSectionShown", { count: visible.length })}
            </Button>
          ) : (
            <p className="inbox-no-actions">{t("inbox.noShownNotices")}</p>
          )}
        </ActionMenu>
      </header>
      {open && (
        <div id={`inbox-section-body-${category}`}>
          <div className="inbox-groups">
            {entries.map(({ group, page }, index) => {
              const key = groupKey(group);
              return (
                <InboxGroupRow
                  key={key}
                  group={group}
                  index={index}
                  groupPage={page}
                  channelName={channelName(group.head)}
                  expanded={expanded.includes(key)}
                  restore={restore?.group === key ? restore : undefined}
                  controller={controller}
                />
              );
            })}
          </div>
          <ErrorState error={tail.error} again={() => void tail.refetch()} />
          {canLoadMore && (
            <Button
              className="inbox-section-more"
              size="sm"
              variant="quiet"
              pending={tail.isFetching}
              onClick={() => {
                if (!started) setStarted(true);
                if (pages.length > 1) void tail.fetchNextPage();
                else if (started) void tail.refetch();
              }}
            >
              {t("inbox.loadGroups")}
            </Button>
          )}
        </div>
      )}
    </section>
  );
}

function PendingGroups() {
  const { t } = useLocale();
  const [visible, setVisible] = useState(false);
  useEffect(() => {
    const timer = window.setTimeout(() => setVisible(true), 150);
    return () => window.clearTimeout(timer);
  }, []);
  return (
    <div role="status" className="inbox-pending">
      <span className="sr-only">{t("common.loading")}</span>
      {visible && (
        <div className="inbox-placeholder" aria-hidden="true">
          {[0, 1, 2].map((index) => (
            <div key={index}>
              <i />
              <span>
                <i />
                <i />
              </span>
            </div>
          ))}
        </div>
      )}
    </div>
  );
}

function InboxIllustration({ archived }: { archived: boolean }) {
  return archived ? (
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
      <g className="guide-accent">
        <circle cx="72" cy="30" r="18" />
        <path d="m64 30 5 5 11-11" />
      </g>
    </svg>
  );
}

type Props = WorkspaceProps & {
  account: string;
  vapid: string | null | undefined;
};

export function Inbox(props: Props) {
  return (
    <InboxView
      key={`${props.account}:${props.workspace.workspace_id}`}
      {...props}
    />
  );
}

function InboxView({ org, workspace, tenancy, account, vapid }: Props) {
  const { t } = useLocale();
  const [params, setParams] = useSearchParams();
  const { archived, unreadOnly, legacySection } = inboxView(params);
  const [restoredGroups, setRestoredGroups] = useState<string[]>([]);
  const expanded = [...params.getAll("expanded"), ...restoredGroups];
  const [overrides, setOverrides] = useState<
    Partial<Record<Category, boolean>>
  >({});
  const where = useLocation();
  const history = useWorkEntry();
  const navigate = useNavigate();
  const scope = { org: org.organization_id, workspace: workspace.workspace_id };
  const locationKey = useRef<string>(undefined);
  useLayoutEffect(() => {
    locationKey.current = where.key;
    return () => {
      locationKey.current = undefined;
    };
  }, [where.key]);
  const [restored, setRestored] = useState<string>();
  const restore =
    restored !== where.key && history?.restore?.kind === "inbox"
      ? history.restore
      : undefined;
  const restoreFocus = useCallback(
    (target: HTMLElement | null, keepGroupOpen = false) => {
      if (!restore) return;
      const category = inboxCategories.find((category) =>
        restore.group.endsWith(`:${category}`),
      );
      if (target && category)
        setOverrides((current) => ({ ...current, [category]: true }));
      if (target && keepGroupOpen) {
        setRestoredGroups((current) =>
          current.includes(restore.group)
            ? current
            : [...current, restore.group],
        );
      }
      const scroll = workScroll();
      setRestored(where.key);
      if (scroll) scroll.scrollTop = restore.scrollTop;
      target?.focus({ preventScroll: true });
      target?.scrollIntoView({ block: "nearest", inline: "nearest" });
    },
    [restore, where.key],
  );
  const [reading, setReading] = useState<Reading | null>(null);
  const [preferencesOpen, setPreferencesOpen] = useState(false);
  const [failure, setFailure] = useState<RowsController["failure"]>(null);
  const [batchFailures, setBatchFailures] = useState(0);
  const action = useAction();

  const active = useQuery({
    queryKey: workspaceKey(scope, "inbox", "sections", unreadOnly),
    queryFn: async ({ signal }) =>
      required(
        await api.GET(`${inboxApi}/sections`, {
          params: { path: scope, query: { unread_only: unreadOnly } },
          signal,
        }),
      ),
    enabled: !archived,
  });
  const archive = useInfiniteQuery({
    queryKey: workspaceKey(scope, "inbox", "groups", "done"),
    initialPageParam: null as string | null,
    queryFn: async ({ pageParam, signal }) =>
      required(
        await api.GET(inboxApi, {
          params: {
            path: scope,
            query: { done: true, ...(pageParam ? { cursor: pageParam } : {}) },
          },
          signal,
        }),
      ),
    getNextPageParam: (page) => page.next_cursor ?? undefined,
    enabled: archived,
  });
  const current = archived ? archive : active;
  // A notice read inline can exit the unread feed while the user is still reading.
  // Keep its spot, but recheck anchor visibility against the unfiltered feed on every invalidation.
  const readAnchor = reading?.notice;
  const readingAccess = useQuery({
    queryKey: workspaceKey(
      scope,
      "inbox",
      "inline-access",
      readAnchor?.anchor_kind ?? null,
      readAnchor?.anchor_id ?? null,
      readAnchor?.category ?? null,
      archived,
    ),
    queryFn: async ({ signal }) =>
      required(
        await api.GET(`${inboxApi}/notices`, {
          params: {
            path: scope,
            query: {
              anchor_kind: readAnchor!.anchor_kind,
              anchor_id: readAnchor!.anchor_id,
              ...(archived
                ? { done: true }
                : { category: readAnchor!.category }),
              limit: 1,
            },
          },
          signal,
        }),
      ),
    enabled: !!readAnchor,
  });
  const lostReading =
    accessLost(current.error) ||
    (!!reading &&
      (accessLost(readingAccess.error) ||
        readable(readingAccess)?.notices.length === 0));
  useEffect(() => {
    if (lostReading) setReading(null);
  }, [lostReading]);
  const inline = lostReading ? null : reading;
  const sectionList =
    readable(active)?.sections.filter(
      ({ total_groups, category }) =>
        total_groups > 0 || (unreadOnly && inline?.group.category === category),
    ) ?? [];
  const archivePages = readable(archive)?.pages;
  const archivedEntries =
    archivePages?.flatMap((page, index) =>
      page.groups.map((group) => ({ group: archiveGroup(group), page: index })),
    ) ?? [];
  const hasArchivedRestore = archivedEntries.some(
    ({ group }) => groupKey(group) === restore?.group,
  );
  const { fetchNextPage: recoverArchivePage, isFetching: archiveFetching } =
    archive;
  const recoverArchive =
    archived &&
    !!restore &&
    !hasArchivedRestore &&
    archive.hasNextPage &&
    archivePages &&
    archivePages.length <= restore.groupPage;
  useEffect(() => {
    if (recoverArchive && !archiveFetching && !archive.error)
      void recoverArchivePage({ cancelRefetch: false });
  }, [recoverArchive, archiveFetching, archive.error, recoverArchivePage]);
  const restoreCategory = sectionList.find(({ category }) =>
    restore?.group.endsWith(`:${category}`),
  )?.category;
  useLayoutEffect(() => {
    if (
      restore &&
      !current.isFetching &&
      (archived ? !hasArchivedRestore && !recoverArchive : !restoreCategory)
    )
      restoreFocus(null);
  }, [
    restore,
    current.isFetching,
    archived,
    hasArchivedRestore,
    recoverArchive,
    restoreCategory,
    restoreFocus,
  ]);

  const channels = useQuery(channelsOptions(scope));
  const people = usePeople(scope);
  const channelIndex = new Map(
    readable(channels)?.map((channel) => [channel.id, channel]),
  );
  function channelName(notice: Notice) {
    if (notice.anchor_kind !== "channel") return undefined;
    const channel = channelIndex.get(notice.anchor_id);
    if (!channel) return t("notice.channel");
    return isDm(channel.kind)
      ? discussionIdentity(channel, account, people, t, t("notice.channel"))
          .name
      : channel.name
        ? `#${channel.name}`
        : t("notice.channel");
  }
  function link(notice: Notice) {
    const channel = channelIndex.get(notice.anchor_id);
    const route =
      notice.anchor_kind === "card"
        ? "cards"
        : notice.anchor_kind === "channel"
          ? channel && isDm(channel.kind)
            ? "dms"
            : "channels"
          : null;
    return route
      ? `${workspacePath(tenancy, org, workspace, route)}/${notice.anchor_id}${inboxNoticeAnchor(notice)}`
      : null;
  }

  async function write(kind: InboxAction, ids: string[]) {
    ensureOk(
      (
        await api.POST(`${inboxApi}/${kind}`, {
          params: { path: scope },
          body: { notification_ids: ids },
        })
      ).response,
    );
  }
  const refresh = () => {
    void queryClient.invalidateQueries({
      queryKey: workspaceKey(scope, "inbox"),
    });
  };
  function bulk(kind: InboxAction, notices: Notice[]) {
    const ids = noticeIds(notices);
    setBatchFailures(0);
    void action.run(async () => {
      let failures = 0;
      for (let index = 0; index < ids.length; index += 100) {
        try {
          await write(kind, ids.slice(index, index + 100));
        } catch {
          failures += 1;
        }
      }
      setBatchFailures(failures);
      if (kind === "done" && inline && ids.includes(inline.notice.id))
        setReading(null);
      refresh();
    });
  }
  function change(kind: InboxAction, notice: Notice) {
    setFailure(null);
    void action.run(async () => {
      try {
        await write(kind, [notice.id]);
      } catch (error) {
        if (locationKey.current === where.key)
          setFailure({
            id: notice.id,
            error,
            retry: () => change(kind, notice),
          });
        return;
      }
      if (kind === "read") markReadingRead(notice.id);
      else
        setReading((current) =>
          current?.notice.id === notice.id ? null : current,
        );
      refresh();
    });
  }
  function markReadingRead(id: string) {
    setReading((current) =>
      current?.notice.id === id
        ? {
            ...current,
            notice: { ...current.notice, read_at: new Date().toISOString() },
          }
        : current,
    );
  }
  function closeReading() {
    if (inline)
      document
        .getElementById(noticeFocusId(inline.notice.id))
        ?.focus({ preventScroll: true });
    setReading(null);
  }
  function open(
    item: Reading,
    source: InboxSource,
    follow: boolean,
    retry = false,
  ) {
    const { notice } = item;
    const destination = link(notice);
    if (!destination && !retry && inline?.notice.id === notice.id) {
      closeReading();
      return;
    }
    if (!destination) setReading(item);
    setFailure(null);
    void action.run(async () => {
      try {
        if (!notice.read_at) await write("read", [notice.id]);
      } catch (error) {
        if (locationKey.current === where.key)
          setFailure({
            id: notice.id,
            error,
            retry: () => open(item, source, follow, true),
          });
        return;
      }
      if (!notice.read_at) {
        markReadingRead(notice.id);
        refresh();
      }
      if (follow && destination && locationKey.current === where.key) {
        if (history) history.open(destination, source);
        else void navigate(destination);
      }
    });
  }

  const [visible, setVisible] = useState<
    ReadonlyMap<string, { category: SectionKey; notices: Notice[] }>
  >(() => new Map());
  const register = useCallback<RowsController["register"]>(
    (key, category, notices) => {
      setVisible((current) => {
        const next = new Map(current);
        if (notices) next.set(key, { category, notices });
        else next.delete(key);
        return next;
      });
    },
    [],
  );
  const forSection = (category: SectionKey) =>
    [...visible.values()].flatMap((row) =>
      row.category === category ? row.notices : [],
    );
  const unreadShown = [...visible.values()]
    .flatMap((row) => row.notices)
    .filter((notice) => !notice.read_at);
  const uniqueUnread = [
    ...new Map(unreadShown.map((notice) => [notice.id, notice])).values(),
  ];
  const reopenable = archived
    ? [
        ...new Map(
          forSection("done")
            .filter((notice) => !resolvedGate(notice))
            .map((notice) => [notice.id, notice]),
        ).values(),
      ]
    : [];
  const page = useRef<HTMLDivElement>(null);
  const toolbarInbox = useRef<HTMLDivElement>(null);
  const [room, setRoom] = useState(false);
  useLayoutEffect(() => {
    if (!page.current) return;
    const observer = new ResizeObserver(([entry]) =>
      setRoom(entry!.contentRect.width >= 1080),
    );
    observer.observe(page.current);
    return () => observer.disconnect();
  }, []);
  const lastFocus = useRef<{
    element: HTMLElement;
    id: string;
    next: string[];
    section: SectionKey;
  } | null>(null);
  useLayoutEffect(() => {
    const focus = lastFocus.current;
    if (
      !focus ||
      focus.element.isConnected ||
      document.activeElement !== document.body
    )
      return;
    const sameRow = document.getElementById(noticeFocusId(focus.id));
    const nextRow = focus.next
      .map((id) => document.getElementById(id))
      .find(Boolean);
    const section = document.getElementById(sectionTitleId(focus.section));
    const target =
      sameRow ??
      nextRow ??
      section ??
      toolbarInbox.current?.querySelector<HTMLElement>(
        "button[aria-checked='true'], button[aria-pressed='true']",
      );
    lastFocus.current = null;
    target?.focus({ preventScroll: true });
    target?.scrollIntoView({ block: "nearest", inline: "nearest" });
  });
  const legacyPlaced = useRef<Category | undefined>(undefined);
  useLayoutEffect(() => {
    if (!legacySection || restore || legacyPlaced.current === legacySection)
      return;
    const heading = document.getElementById(sectionTitleId(legacySection));
    if (heading) {
      legacyPlaced.current = legacySection;
      setOverrides((current) => ({
        ...current,
        [legacySection]: current[legacySection] ?? true,
      }));
      heading.focus({ preventScroll: true });
      heading.scrollIntoView({ block: "nearest", inline: "nearest" });
    }
  }, [legacySection, restore, sectionList.length]);
  function reset() {
    setReading(null);
    setFailure(null);
    setBatchFailures(0);
  }
  function setUnread(enabled: boolean) {
    const next = new URLSearchParams(params);
    if (enabled) next.set("unread", "1");
    else next.delete("unread");
    reset();
    setParams(next, { replace: true });
  }
  const controller: RowsController = {
    scope,
    unreadOnly,
    pending: action.pending,
    preferencesOpen,
    reading: inline,
    failure,
    link,
    toggleGroup(key) {
      const next = new URLSearchParams(params);
      if (expanded.includes(key)) {
        next.delete("expanded", key);
        if (restoredGroups.includes(key))
          setRestoredGroups((current) =>
            current.filter((group) => group !== key),
          );
        if (inline && groupKey(inline.group) === key && inline.childIndex >= 0)
          closeReading();
      } else next.append("expanded", key);
      setParams(next, { replace: true, preventScrollReset: true });
    },
    closeReading,
    open,
    change,
    register,
    restoreFocus,
  };
  const left = sectionList.filter(
    ({ category }) => category === "needs_action" || category === "mention",
  );
  const right = sectionList.filter(
    ({ category }) => category === "system" || category === "update",
  );
  const both = !!(left.length && right.length);
  const absoluteEmpty =
    !current.error &&
    current.isSuccess &&
    (archived ? archivedEntries.length === 0 : sectionList.length === 0);
  const renderSection = (section: Section) => {
    const focusRestore = restoreCategory === section.category;
    const force =
      focusRestore ||
      (legacySection === section.category &&
        legacyPlaced.current !== section.category);
    return (
      <InboxSectionView
        key={section.category}
        section={section}
        wide={room && both}
        first={sectionList[0] === section}
        override={force ? true : overrides[section.category]}
        toggle={(open) => {
          if (focusRestore) setRestored(where.key);
          setOverrides((current) => ({ ...current, [section.category]: open }));
        }}
        expanded={expanded}
        controller={controller}
        restore={focusRestore ? restore : undefined}
        visible={forSection(section.category)}
        bulk={bulk}
        channelName={channelName}
      />
    );
  };

  return (
    <ListPage className="product-page inbox-page" ref={page}>
      <WorkBar>
        <Button
          variant="quiet"
          size="sm"
          icon={<Icon name="settings" />}
          aria-label={t("inbox.settings")}
          tooltip={t("inbox.settings")}
          onClick={() => setPreferencesOpen(true)}
        />
        <ActionMenu label={t("common.moreActions")}>
          {uniqueUnread.length ? (
            <Button
              variant="quiet"
              icon={<Icon name="mailOpen" />}
              disabled={action.pending}
              onClick={() => bulk("read", uniqueUnread)}
            >
              {t("inbox.markShown", { count: uniqueUnread.length })}
            </Button>
          ) : (
            !reopenable.length && (
              <p className="inbox-no-actions">{t("inbox.noShownUnread")}</p>
            )
          )}
          {reopenable.length > 0 && (
            <Button
              variant="quiet"
              icon={<Icon name="undo" />}
              disabled={action.pending}
              onClick={() => bulk("reopen", reopenable)}
            >
              {t("inbox.reopenShown", { count: reopenable.length })}
            </Button>
          )}
        </ActionMenu>
      </WorkBar>
      <div
        className="inbox-content"
        data-inbox-dual={(!archived && both) || undefined}
      >
        <div className="inbox-toolbar" ref={toolbarInbox}>
          <SegmentedControl
            label={t("inbox.view")}
            value={archived ? "done" : "active"}
            options={[
              { value: "active", label: t("nav.inbox") },
              { value: "done", label: t("inbox.archived") },
            ]}
            onChange={(view) => {
              if ((view === "done") === archived) return;
              reset();
              setParams(view === "done" ? { tab: "done" } : {}, {
                replace: true,
              });
            }}
          />
          {!archived && (
            <Button
              variant="quiet"
              size="sm"
              className="inbox-filter"
              icon={<Icon name="sliders" />}
              aria-pressed={unreadOnly}
              onClick={() => setUnread(!unreadOnly)}
            >
              {t("inbox.unreadOnly")}
            </Button>
          )}
        </div>
        {preferencesOpen && (
          <InboxPreferences
            account={account}
            vapid={vapid}
            close={() => setPreferencesOpen(false)}
          />
        )}
        <ErrorState
          error={current.error}
          again={() => void current.refetch()}
        />
        {batchFailures > 0 && (
          <p className="inbox-batch-error" role="alert">
            {t("inbox.batchFailures", { count: batchFailures })}
          </p>
        )}
        {current.isPending && <PendingGroups />}
        {absoluteEmpty && (
          <EmptyState
            title={t(
              archived
                ? "inbox.archiveEmpty"
                : unreadOnly
                  ? "inbox.unreadEmpty"
                  : "inbox.activeEmpty",
            )}
            illustration={<InboxIllustration archived={archived} />}
          >
            {unreadOnly && (
              <Button variant="quiet" onClick={() => setUnread(false)}>
                {t("inbox.showAllNotices")}
              </Button>
            )}
          </EmptyState>
        )}
        {!accessLost(current.error) && (
          <div
            data-inbox-list
            onFocusCapture={(event) => {
              const row = event.target.closest<HTMLElement>("[data-inbox-row]");
              const section = row?.closest<HTMLElement>("[data-inbox-section]");
              if (!row?.dataset.inboxRow || !section?.dataset.inboxSection) {
                lastFocus.current = null;
                return;
              }
              const titles = Array.from(
                section.querySelectorAll<HTMLElement>("[data-inbox-headline]"),
              );
              const index = titles.findIndex(
                ({ id }) => id === noticeFocusId(row.dataset.inboxRow!),
              );
              lastFocus.current = {
                element: event.target,
                id: row.dataset.inboxRow,
                next: titles.slice(index + 1).map(({ id }) => id),
                section: section.dataset.inboxSection as SectionKey,
              };
            }}
          >
            {archived ? (
              <section
                data-inbox-section="done"
                aria-label={t("inbox.archived")}
              >
                <div className="inbox-groups">
                  {archivedEntries.map(({ group, page }, index) => {
                    const key = groupKey(group);
                    return (
                      <InboxGroupRow
                        key={key}
                        group={group}
                        index={index}
                        groupPage={page}
                        channelName={channelName(group.head)}
                        expanded={expanded.includes(key)}
                        restore={restore?.group === key ? restore : undefined}
                        controller={controller}
                      />
                    );
                  })}
                </div>
                {archive.hasNextPage && (
                  <Button
                    className="inbox-section-more"
                    size="sm"
                    variant="quiet"
                    pending={archive.isFetchingNextPage}
                    onClick={() => void archive.fetchNextPage()}
                  >
                    {t("inbox.loadGroups")}
                  </Button>
                )}
              </section>
            ) : (
              sectionList.length > 0 && (
                <div className="inbox-columns">
                  {left.length > 0 && (
                    <div className="inbox-column">
                      {left.map(renderSection)}
                    </div>
                  )}
                  {right.length > 0 && (
                    <div className="inbox-column inbox-column--secondary">
                      {right.map(renderSection)}
                    </div>
                  )}
                </div>
              )
            )}
          </div>
        )}
      </div>
    </ListPage>
  );
}
