import { noticeIds, visibleNotices } from "../api/inbox-selection";
import { SegmentedControl, SettingsCard, SettingRow } from "../components/ui";
import { useInfiniteQuery, useQuery } from "@tanstack/react-query";
import { useCallback, useId, useLayoutEffect, useMemo, useState } from "react";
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
  titleCase,
  workspaceKey,
  type Scope,
} from "../api/workspace";
import { cardOptions } from "../api/boards";
import { changePush, hasPush, pushSupported } from "../api/push";
import {
  Button,
  EmptyState,
  ErrorState,
  Icon,
  Skeleton,
  ToggleSwitch,
} from "../components/ui";
import { StatusIcon } from "../components/ui/StatusIcon";
import { useAction } from "../components/ui/action";
import { workspacePath } from "../routes";
import { WorkspaceHeading, type WorkspaceProps } from "./Workspace";

const tabs = ["needs_action", "mention", "system", "update", "done"] as const;
const labels = {
  needs_action: "Needs action",
  mention: "Mentions",
  system: "System",
  update: "Updates",
  done: "Done",
};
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
}: {
  account: string;
  vapid: string | null | undefined;
}) {
  const supported = !!vapid && pushSupported();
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
  const [expanded, setExpanded] = useState(false);
  const preferencesId = useId();
  return (
    <section className="inbox-preferences">
      <Button
        size="sm"
        aria-expanded={expanded}
        aria-controls={preferencesId}
        onClick={() => setExpanded(!expanded)}
        icon={<Icon name="chevron" />}
      >
        Notification settings
      </Button>
      <div id={preferencesId} hidden={!expanded}>
        <SettingsCard
          title="Browser reminders"
          detail="Choose which Inbox categories can send reminders to this browser."
        >
          {supported && (
            <SettingRow label="Web Push">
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
                  <SettingRow key={tab} label={labels[tab]}>
                    <ToggleSwitch
                      checked={!!settings.data?.[key]}
                      disabled={action.pending}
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
      </div>
    </section>
  );
}

function NoticeRows({
  notices,
  cardLink,
  open,
  group,
  register,
}: {
  group: string;
  register: RegisterRows;
  notices: Notice[];
  cardLink: (_notice: Notice) => string | null;
  open: (_notice: Notice) => void;
}) {
  // Only mounted rows participate in a bulk action. Hidden or unmounted
  // anchors remove their registration in the same commit.
  useLayoutEffect(() => {
    register(group, notices);
    return () => register(group, null);
  }, [group, notices, register]);
  return (
    <ul className="notice-list">
      {notices.map((notice) => {
        const link = cardLink(notice);
        const title = notice.title ?? titleCase(notice.reason);
        return (
          <li key={notice.id}>
            <span
              className={`notice-dot${alerting(notice) ? " notice-dot--gate" : ""}`}
              data-unread={!notice.read_at || undefined}
              aria-label={notice.read_at ? "Read" : "Unread"}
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
              {new Date(notice.created_at).toLocaleString(undefined, {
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
  scope,
  cardLink,
  open,
  change,
  pending,
  register,
  tab,
}: {
  group: Group;
  register: RegisterRows;
  tab: Tab;
  scope: Scope;
  cardLink: (_notice: Notice) => string | null;
  open: (_notice: Notice) => void;
  change: (_action: Action, _notices: Notice[]) => void;
  pending: boolean;
}) {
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
  const rows = useMemo(
    () =>
      expanded && pages
        ? pages.flatMap(({ notices }) => notices)
        : group.notices.slice(0, 5),
    [expanded, pages, group.notices],
  );
  const latest = rows[0];
  if (
    !latest ||
    accessLost(notices.error) ||
    (group.anchor_kind === "card" && accessLost(anchorQuery.error))
  )
    return null;
  const source = titleCase(latest.source_kind);
  const subject = anchor?.title ?? latest.title ?? titleCase(group.anchor_kind);
  const meta = [
    anchor ? `#${anchor.card_number}` : titleCase(group.anchor_kind),
    source,
    labels[group.category],
  ];
  return (
    <article className="inbox-group">
      <header>
        <span className="inbox-source" aria-hidden="true">
          {source[0]}
        </span>
        <div>
          <h2>{subject}</h2>
          <span className="muted">{[...new Set(meta)].join(" · ")}</span>
        </div>
        {alerting(latest) && <StatusIcon kind="blocked" />}
        <Button
          variant="quiet"
          onClick={() => setExpanded(!expanded)}
          aria-expanded={expanded}
        >
          {expanded ? "Collapse" : "Expand"}
          <span className="sr-only"> {subject}</span>
        </Button>
      </header>
      <NoticeRows
        notices={rows}
        group={groupKey(group, tab)}
        register={register}
        cardLink={cardLink}
        open={open}
      />
      <ErrorState error={notices.error} />
      <footer>
        {expanded && notices.hasNextPage && (
          <Button
            variant="quiet"
            disabled={notices.isFetchingNextPage}
            onClick={() => void notices.fetchNextPage()}
          >
            Load more notices
          </Button>
        )}
        {rows.some((notice) => !notice.read_at) && (
          <Button
            size="sm"
            disabled={pending}
            onClick={() =>
              change(
                "read",
                rows.filter((notice) => !notice.read_at),
              )
            }
          >
            Mark shown read
          </Button>
        )}
        <Button
          size="sm"
          disabled={pending || rows.length === 0}
          onClick={() => change(group.done ? "reopen" : "done", rows)}
        >
          {group.done ? "Reopen shown" : "Done with shown"}
        </Button>
      </footer>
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
  const cardLink = (notice: Notice) =>
    notice.anchor_kind === "card"
      ? `${workspacePath(tenancy, org, workspace, "cards")}/${notice.anchor_id}${alerting(notice) ? "#blocking-gate" : ""}`
      : null;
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
  return (
    <div className="product-page inbox-page">
      <WorkspaceHeading
        title="Inbox"
        detail={`Notifications from ${workspace.name}.`}
      />
      <div className="inbox-toolbar">
        <SegmentedControl
          label="Inbox categories"
          value={tab}
          options={tabs.map((value) => ({ value, label: labels[value] }))}
          onChange={(entry) => {
            setTab(entry);
            setSelected(null);
          }}
        />
      </div>
      <Preferences account={account} vapid={vapid} />
      <ErrorState
        error={query.error ?? action.error}
        {...(query.error ? { again: () => void query.refetch() } : {})}
      />
      {query.isPending && <Skeleton label="Loading Inbox" />}
      {groups?.length === 0 && (
        <EmptyState
          title={
            tab === "done" ? "Nothing marked done" : "You’re all caught up"
          }
          detail={
            tab === "done"
              ? "Notices you mark done will appear here."
              : `New ${labels[tab].toLowerCase()} notices will appear here.`
          }
        />
      )}
      {!!shown.length && (
        <div className="inbox-bulk">
          <span>Shown notices</span>
          <Button
            variant="quiet"
            disabled={
              action.pending || !shown.some((notice) => !notice.read_at)
            }
            onClick={() =>
              void action.run(() =>
                mutate(
                  "read",
                  shown.filter((notice) => !notice.read_at),
                ),
              )
            }
          >
            Mark shown notices read
          </Button>
          <Button
            variant="quiet"
            disabled={action.pending}
            onClick={() =>
              void action.run(() =>
                mutate(tab === "done" ? "reopen" : "done", shown),
              )
            }
          >
            {tab === "done"
              ? "Reopen shown notices"
              : "Done with shown notices"}
          </Button>
        </div>
      )}
      {selected && !accessLost(query.error) && (
        <section className="inbox-selection">
          <h2>{selected.title ?? titleCase(selected.reason)}</h2>
          <p>{selected.body}</p>
          <Button variant="quiet" onClick={() => setSelected(null)}>
            Close notice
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
          Load more groups
        </Button>
      )}
    </div>
  );
}
