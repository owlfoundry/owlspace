import { Tooltip } from "../../components/ui/Tooltip";
import { ListPage } from "../../components/layout/PageLayout";
import { WorkBar } from "../../shell/WorkBar";
import { LabelTag, PriorityBadge } from "../../components/ui/Signals";
import { codeLabel } from "../../i18n/labels";
import { useLocale } from "../../i18n/provider";
import { useQueries, useQuery } from "@tanstack/react-query";
import { useLayoutEffect, useRef, useState } from "react";
import { Link, useLocation, useNavigate } from "react-router";
import {
  boardsOptions,
  cardOptions,
  cardsOptions,
  columnsOptions,
  type Card,
} from "../../api/boards";
import { accessLost, readable, type Scope } from "../../api/workspace";
import {
  Avatar,
  Button,
  Dialog,
  EmptyState,
  ErrorState,
  Skeleton,
  Combobox,
} from "../../components/ui";
import { StatusIcon } from "../../components/ui/StatusIcon";
import { workspacePath } from "../../routes";
import { type WorkspaceProps } from "../Workspace";
import { CardsIllustration } from "./BoardGuides";
import { CardNumber } from "./CardPresentation";
import { SavedViewManager } from "./SavedViews";
import { type ReturnContext } from "./cardNavigation";
import { useCardView, CardViewToolbar } from "./BoardToolbar";

const englishCategories: Record<Card["category"], string> = {
  backlog: "Backlog",
  ready: "Ready",
  active: "In progress",
  review: "In review",
  blocked: "Blocked",
  done: "Done",
  cancelled: "Canceled",
};

export function WorkspaceCards({
  props,
  scope,
  account,
  writable,
  canManage,
  open,
}: {
  props: WorkspaceProps;
  scope: Scope;
  account: string;
  writable: boolean;
  canManage: boolean;
  open: (_id: string, _context: ReturnContext) => void;
}) {
  const { t } = useLocale();
  const where = useLocation();
  const navigate = useNavigate();
  const [manage, setManage] = useState(false);
  const root = workspacePath(props.tenancy, props.org, props.workspace);
  const base = `${root}/boards`;
  const boardList = useQuery(boardsOptions(scope));
  const boards = readable(boardList) ?? [];
  const model = useCardView(scope, null, where.search, null);
  const { cards, cardsQuery, selected, filtered, views } = model;
  const boardIds = [...new Set(cards?.map(({ board_id }) => board_id))];
  const columns = useQueries({
    queries: boardIds.map((id) => columnsOptions(scope, id)),
  });
  const locations = new Map(
    columns.flatMap((query) =>
      (readable(query) ?? []).map(
        (column) => [column.id, column.name] as const,
      ),
    ),
  );
  const details = useQueries({
    queries: (cards ?? []).map((entry) => ({
      ...cardOptions(scope, entry.id),
      enabled: entry.summary == null,
    })),
  });

  const empty = cards?.length === 0;
  const checkActiveCards =
    empty && !filtered && views.views.isSuccess && views.effective.isSuccess;
  const allCards = useQuery({
    ...cardsOptions(scope),
    enabled: checkActiveCards,
  });
  const error =
    cardsQuery.error ??
    boardList.error ??
    views.effective.error ??
    views.views.error ??
    (checkActiveCards ? allCards.error : null);
  const loading =
    !cards ||
    (empty &&
      (boardList.isPending ||
        views.effective.isPending ||
        views.views.isPending ||
        (checkActiveCards && allCards.isPending)));
  const focus =
    where.state && typeof where.state === "object"
      ? (where.state as { workspaceCardFocus?: string }).workspaceCardFocus
      : undefined;
  const restoredFocus = useRef<string | null>(null);
  useLayoutEffect(() => {
    if (!focus || restoredFocus.current === focus) return;
    const link = document.getElementById(`workspace-card-${focus}`);
    if (link) {
      link.focus();
      restoredFocus.current = focus;
    }
  }, [cards, focus]);
  const changeView = (id: string) =>
    navigate(`${base}?scope=workspace&view=${id}`, { replace: true });
  return (
    <ListPage className="product-page workspace-cards-page">
      <WorkBar title={<strong>{t("nav.allCards")}</strong>} />
      <CardViewToolbar
        model={model}
        changeParams={(params) =>
          navigate(`${base}?${params}`, { replace: true })
        }
        changeView={changeView}
        manage={() => setManage(true)}
        secondary={
          boards.length > 0 && (
            <Combobox
              className="workspace-board-jump"
              align="end"
              aria-label={t("workspaceCardsList.goToBoard")}
              value=""
              placeholder={t("workspaceCardsList.goToBoard2")}
              options={boards.map((board) => ({
                value: board.id,
                label: board.name,
              }))}
              onValueChange={(next) => navigate(`${base}/${next}`)}
            />
          )
        }
      />
      <ErrorState
        error={error}
        again={() => {
          if (cardsQuery.isError) void cardsQuery.refetch();
          if (boardList.isError) void boardList.refetch();
          if (model.views.effective.isError)
            void model.views.effective.refetch();
          if (model.views.views.isError) void model.views.views.refetch();
          if (checkActiveCards && allCards.isError) void allCards.refetch();
        }}
      />
      {loading && !error && (
        <Skeleton label={t("workspaceCardsList.loadingWorkspaceCards")} />
      )}
      {empty &&
        !error &&
        !loading &&
        (filtered || allCards.data?.length ? (
          <EmptyState variant="filtered" title={t("board.noMatching")}>
            <Button onClick={() => changeView("all")}>
              {t("common.clearFilters")}
            </Button>
          </EmptyState>
        ) : (
          <EmptyState
            illustration={<CardsIllustration />}
            title={t("workspaceCardsList.noActiveCards")}
            detail={t(
              writable
                ? "workspaceCardsList.createACardInAnyBoardTo"
                : "workspaceCardsList.cardsAcrossBoards",
            )}
          >
            <Link className="button button--secondary" to={base}>
              {t("workspaceCardsList.browseBoards")}
            </Link>
          </EmptyState>
        ))}
      {!!cards?.length && (
        <table
          className="workspace-card-rows"
          aria-label={t("workspaceCardsList.workspaceCards")}
        >
          <thead>
            <tr>
              <th scope="col">
                <span className="sr-only">{t("deliveryHistory.status")}</span>
              </th>
              <th scope="col" className="workspace-card-priority">
                {t("board.priority")}
              </th>
              <th scope="col" className="workspace-card-core">
                {t("card.title")}
              </th>
              <th scope="col" className="workspace-card-origin">
                {t("board.column")}
              </th>
              <th scope="col" className="workspace-card-owners">
                {t("card.assignees")}
              </th>
              <th scope="col" className="workspace-card-labels">
                {t("card.labels")}
              </th>
            </tr>
          </thead>
          <tbody>
            {cards.map((entry, index) => {
              const summary = entry.summary;
              const detail = details[index];
              if (summary == null && detail && accessLost(detail.error))
                return null;
              const board = boards.find(({ id }) => id === entry.board_id);
              const column = locations.get(entry.column_id);
              const snapshot = detail ? readable(detail) : undefined;
              const freshSnapshot =
                snapshot && snapshot.revision >= entry.revision
                  ? snapshot
                  : undefined;
              const ids =
                freshSnapshot?.assignee_principal_ids ??
                (summary
                  ? summary.assignee_principal_ids
                  : snapshot?.assignee_principal_ids);
              const assignees = model.people.members.filter(
                ({ principal_id }) => ids?.includes(principal_id),
              );
              const tags = model.labels.filter(
                (label) =>
                  !label.archived_at && entry.label_ids.includes(label.id),
              );
              const origin = [board?.name, column].filter(Boolean).join(" / ");
              const category = codeLabel(t, entry.category);
              const normalizedColumn = column?.trim().toLowerCase();
              const repeatsCategory = [
                category,
                englishCategories[entry.category],
              ].some((label) => label.toLowerCase() === normalizedColumn);
              const mobileOrigin = [
                board?.name,
                repeatsCategory ? undefined : column,
              ]
                .filter(Boolean)
                .join(" / ");
              const assigneeNames = assignees
                .map(({ display_name }) => display_name)
                .join(", ");
              return (
                <tr key={entry.id}>
                  <td className="workspace-card-status-cell">
                    <Tooltip text={category}>
                      <span className="workspace-card-status" tabIndex={0}>
                        <StatusIcon kind={entry.category} />
                        <span className="sr-only">{category}</span>
                      </span>
                    </Tooltip>
                  </td>
                  <td className="workspace-card-priority">
                    <PriorityBadge priority={entry.priority} compact />
                  </td>
                  <td className="workspace-card-core">
                    <Link
                      className="workspace-card-title"
                      id={`workspace-card-${entry.id}`}
                      to={`${root}/cards/${entry.id}`}
                      onClick={(event) => {
                        if (
                          event.metaKey ||
                          event.ctrlKey ||
                          event.altKey ||
                          event.shiftKey ||
                          event.button !== 0
                        )
                          return;
                        event.preventDefault();
                        open(entry.id, {
                          board: entry.board_id,
                          search: where.search,
                          hash: where.hash,
                          focus: entry.id,
                          scroll: 0,
                          workspaceList: true,
                        });
                      }}
                    >
                      <CardNumber card={entry} />
                      <strong>{entry.title}</strong>
                    </Link>
                    <div className="workspace-card-meta-mobile">
                      <span className="workspace-card-status">
                        <StatusIcon kind={entry.category} />
                        {category}
                      </span>
                      {entry.priority !== "none" && (
                        <PriorityBadge priority={entry.priority} compact />
                      )}
                      {mobileOrigin && <bdi>{mobileOrigin}</bdi>}
                    </div>
                  </td>
                  <td className="workspace-card-origin">
                    {origin && (
                      <Link to={`${base}/${entry.board_id}`}>{origin}</Link>
                    )}
                  </td>
                  <td className="workspace-card-owners">
                    <Tooltip text={assigneeNames || undefined} describe>
                      <div
                        className="row"
                        tabIndex={assigneeNames ? 0 : undefined}
                      >
                        {!ids ? (
                          <span
                            className="muted"
                            aria-label={
                              detail?.isPending
                                ? t("common.loading")
                                : undefined
                            }
                          >
                            …
                          </span>
                        ) : !assignees.length ? (
                          <span className="muted">—</span>
                        ) : null}
                        {assignees
                          .slice(0, 2)
                          .map(({ principal_id, display_name }) => (
                            <Avatar
                              key={principal_id}
                              name={display_name}
                              size="sm"
                            />
                          ))}
                        {assignees.length > 2 && (
                          <small>+{assignees.length - 2}</small>
                        )}
                      </div>
                    </Tooltip>
                  </td>
                  <td className="workspace-card-labels">
                    <div className="row">
                      {tags.map((label) => (
                        <LabelTag key={label.id} label={label} />
                      ))}
                    </div>
                  </td>
                </tr>
              );
            })}
          </tbody>
        </table>
      )}
      <Dialog
        open={manage}
        close={() => setManage(false)}
        title={t("board.views")}
      >
        {manage && (
          <SavedViewManager
            scope={scope}
            board={null}
            account={account}
            canWrite={writable}
            canManage={canManage}
            model={model.views}
            selected={selected}
            select={changeView}
            filters={model.filters}
          />
        )}
      </Dialog>
    </ListPage>
  );
}
