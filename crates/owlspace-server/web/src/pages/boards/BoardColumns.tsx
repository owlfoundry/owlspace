import { Tooltip } from "../../components/ui/Tooltip";
import { CanvasPage, ListPage } from "../../components/layout/PageLayout";
import { cardTitleLimit, scalarCount } from "../../api/text-limits";
import { ValidationError } from "../../i18n/validation-error";
import { WorkBar } from "../../shell/WorkBar";
import { ActionMenu } from "../../components/ui/ActionMenu";
import { LabelTag, PriorityBadge } from "../../components/ui/Signals";
import { priorityLabels } from "../../i18n/labels";
import { useLocale } from "../../i18n/provider";
import { RefreshCue, SurfaceSkeleton } from "../../components/ui/Loading";
import { useQuery } from "@tanstack/react-query";
import { useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { Link, useLocation, useNavigate } from "react-router";
import { api, type Schema } from "../../api/session";
import {
  boardOptions,
  cardOptions,
  cardsOptions,
  checkRevision,
  columnsOptions,
  canMove,
  moveCard,
  nextPosition,
  type Board,
  type Card,
  type CardSnapshot,
  type Column,
  type People,
} from "../../api/boards";
import {
  accessLost,
  boardApi,
  priorities,
  readable,
  type Scope,
} from "../../api/workspace";
import { refreshWorkspace } from "../../api/ws";
import {
  Avatar,
  Button,
  Dialog,
  EmptyState,
  ErrorState,
  Field,
  Input,
  Select,
  Skeleton,
  Option,
} from "../../components/ui";
import { StatusIcon } from "../../components/ui/StatusIcon";
import { field, useAction } from "../../components/ui/action";
import { workspacePath } from "../../routes";
import { type WorkspaceProps } from "../Workspace";
import { CardNumber, Execution } from "./CardPresentation";
import { AddColumn, BoardSettings } from "./BoardSettings";
import { CardInspector } from "./CardInspector";
import { SavedViewManager } from "./SavedViews";
import { type ReturnContext } from "./cardNavigation";
import { useCardView, CardViewToolbar } from "./BoardToolbar";

const terminal = (card: Card) =>
  card.category === "done" || card.category === "cancelled";

const prerequisiteUnsatisfied = (
  cards: Card[],
  cardsLoaded: boolean,
  id: string,
) => {
  const match = cards.find((item) => item.id === id);
  return match ? Boolean(match.archived_at) || !terminal(match) : cardsLoaded;
};

function CardFace({
  scope,
  card,
  cards,
  cardsLoaded,
  labels,
  milestones,
  people,
  href,
  returnTo,
  open,
  columns,
  writable,
  move,
  select,
  dragging,
  dragged,
}: {
  scope: Scope;
  card: Card;
  cards: Card[];
  cardsLoaded: boolean;
  labels: Schema<"Label">[];
  milestones: Schema<"Milestone">[];
  people: People;
  href: string;
  returnTo: () => ReturnContext;
  open: (_id: string, _context: ReturnContext) => void;
  columns: Column[];
  writable: boolean;
  move: (_card: Card, _column: Column) => void;
  select: boolean;
  dragging: (_card: Card | null) => void;
  dragged: boolean;
}) {
  const { t } = useLocale();
  const summary = card.summary;
  const details = useQuery({
    ...cardOptions(scope, card.id),
    enabled: summary == null,
  });
  const snapshot = readable(details);
  if (summary == null && accessLost(details.error)) return null;
  const newerSnapshot =
    snapshot && snapshot.revision > card.revision ? snapshot : undefined;
  const hasOpenGate = newerSnapshot
    ? Boolean(newerSnapshot.blocking_gate)
    : summary
      ? summary.has_open_gate
      : Boolean(snapshot?.blocking_gate);
  const blocked = newerSnapshot
    ? newerSnapshot.prerequisite_ids.some((id) =>
        prerequisiteUnsatisfied(cards, cardsLoaded, id),
      )
    : summary
      ? summary.dependency_blocked
      : Boolean(
          snapshot?.prerequisite_ids.some((id) =>
            prerequisiteUnsatisfied(cards, cardsLoaded, id),
          ),
        );
  const tags = labels.filter(
    (label) => !label.archived_at && card.label_ids.includes(label.id),
  );
  const milestone = milestones.find(
    (milestone) => !milestone.archived_at && milestone.id === card.milestone_id,
  );
  const assigneeIds =
    newerSnapshot?.assignee_principal_ids ??
    (summary
      ? summary.assignee_principal_ids
      : snapshot?.assignee_principal_ids);
  const assignees = people.members.filter(({ principal_id }) =>
    assigneeIds?.includes(principal_id),
  );
  const currentCard = newerSnapshot ?? card;
  const legal =
    writable && !hasOpenGate
      ? columns.filter(
          (column) =>
            column.id !== card.column_id && canMove(currentCard, column),
        )
      : [];
  return (
    <article
      className={`board-card ui-card${hasOpenGate ? " ui-card--gate" : ""}`}
      data-selected={select || undefined}
      data-dragged={dragged || undefined}
      draggable={writable && !hasOpenGate}
      onDragStart={(event) => {
        if (!writable || hasOpenGate) {
          event.preventDefault();
          return;
        }
        event.dataTransfer.setData("text/plain", card.id);
        event.dataTransfer.effectAllowed = "move";
        dragging(currentCard);
      }}
      onDragEnd={() => dragging(null)}
    >
      <Tooltip
        text={assignees.map(({ display_name }) => display_name).join(", ")}
        describe
      >
        <Link
          className="board-card-link"
          id={`board-card-${card.id}`}
          to={href}
          onClick={(event) => {
            if (
              event.metaKey ||
              event.ctrlKey ||
              event.altKey ||
              event.shiftKey ||
              event.button !== 0
            )
              return;
            // The browser link remains canonical for opening in a new tab.
            event.preventDefault();
            open(card.id, returnTo());
          }}
        >
          <span className="board-card-top">
            <CardNumber card={card} />
            {card.priority !== "none" && (
              <PriorityBadge compact priority={card.priority} />
            )}
          </span>
          <strong>{card.title}</strong>
          {assignees[0] && (
            <span className="board-card-people">
              <Avatar name={assignees[0].display_name} />
              <bdi>{assignees[0].display_name}</bdi>
              {assignees.length > 1 && <small>+{assignees.length - 1}</small>}
            </span>
          )}
        </Link>
      </Tooltip>
      {hasOpenGate ? (
        <div className="gate-cue">
          <StatusIcon kind="blocked" /> {t("card.decision")}
        </div>
      ) : blocked ? (
        <div>
          <span className="meta-pill">{t("card.waiting")}</span>
        </div>
      ) : null}
      {(tags.length > 0 ||
        milestone ||
        card.sub_cards_total > 0 ||
        card.execution_agent_id) && (
        <div className="card-meta">
          {tags.map((tag) => (
            <LabelTag label={tag} key={tag.id} />
          ))}
          {milestone && <span className="meta-pill">{milestone.name}</span>}
          {card.sub_cards_total > 0 && (
            <span className="meta-pill">
              {t("board.childProgress", {
                done: card.sub_cards_done,
                total: card.sub_cards_total,
              })}
            </span>
          )}
          <Execution card={card} people={people} />
        </div>
      )}
      {legal.length > 0 && (
        <div className="board-card-menu">
          <ActionMenu label={t("common.moreActions")}>
            <small>{t("board.move")}</small>
            {legal.map((column) => (
              <Button
                key={column.id}
                size="sm"
                variant="quiet"
                icon={<StatusIcon kind={column.category} />}
                onClick={() => move(currentCard, column)}
              >
                {column.name}
              </Button>
            ))}
          </ActionMenu>
        </div>
      )}
    </article>
  );
}

function CreateCard({
  scope,
  board,
  columns,
  cards,
  close,
  initial,
}: {
  scope: Scope;
  board: Board;
  columns: Column[];
  cards: Card[];
  close: () => void;
  initial: string;
}) {
  const { t } = useLocale();
  const action = useAction();
  return (
    <form
      className="product-form"
      onSubmit={(event) => {
        event.preventDefault();
        const data = new FormData(event.currentTarget);
        const column = columns.find(({ id }) => id === field(data, "column"));
        if (!column) return;
        const priority = priorities.find(
          (value) => value === field(data, "priority"),
        );
        void action.run(async () => {
          const title = field(data, "title");
          if (scalarCount(title) > cardTitleLimit)
            throw new ValidationError("card.titleLimit");
          checkRevision(
            await api.POST(`${boardApi}/cards`, {
              params: { path: { ...scope, board: board.id } },
              body: {
                title,
                column_id: column.id,
                position: nextPosition(cards, column.id),
                priority: priority ?? "none",
                expected_board_revision: board.revision,
                expected_column_revision: column.revision,
              },
            }),
          );
          await refreshWorkspace(scope, `board:${board.id}`);
          close();
        });
      }}
    >
      <Field label={t("card.title")}>
        <Input autoFocus required name="title" />
      </Field>
      <Field label={t("board.column")}>
        <Select name="column" defaultValue={initial}>
          {columns
            .filter((entry) => entry.category === "backlog")
            .map((entry) => (
              <Option key={entry.id} value={entry.id}>
                {entry.name}
              </Option>
            ))}
        </Select>
      </Field>
      <Field label={t("board.priority")}>
        <Select name="priority">
          {priorities.map((value) => (
            <Option key={value} value={value}>
              {t(priorityLabels[value])}
            </Option>
          ))}
        </Select>
      </Field>
      <ErrorState error={action.error} />
      <Button type="submit" variant="primary" disabled={action.pending}>
        {t("card.create")}
      </Button>
    </form>
  );
}

function InspectorFrame({
  children,
  close,
}: {
  children: ReactNode;
  close: () => void;
}) {
  const { t } = useLocale();
  const ref = useRef<HTMLDialogElement>(null);
  useLayoutEffect(() => {
    const dialog = ref.current;
    if (!dialog) return;
    dialog.showModal();
    return () => dialog.close();
  }, []);
  return (
    <dialog
      className="inspector-frame"
      aria-label={t("card.inspector")}
      ref={ref}
      onCancel={(event) => {
        if (event.target !== event.currentTarget) return;
        event.stopPropagation();
        event.preventDefault();
        close();
      }}
    >
      <aside className="card-inspector" aria-label={t("card.details")}>
        {children}
      </aside>
    </dialog>
  );
}

export function BoardSurface({
  props,
  scope,
  boardId,
  card,
  cardLoading,
  cardError,
  context,
  account,
  writable,
  canManage,
  back,
  open,
}: {
  props: WorkspaceProps;
  scope: Scope;
  boardId: string;
  card: CardSnapshot | undefined;
  cardLoading: boolean;
  cardError?: unknown;
  context: ReturnContext | undefined;
  account: string;
  writable: boolean;
  canManage: boolean;
  back: () => void;
  open: (_id: string, _context: ReturnContext) => void;
}) {
  const { t } = useLocale();
  const where = useLocation();
  const navigate = useNavigate();
  const boardQuery = useQuery(boardOptions(scope, boardId));
  const columnsQuery = useQuery(columnsOptions(scope, boardId));
  const all = useQuery(cardsOptions(scope, true));
  const [dialog, setDialog] = useState<"settings" | "columns" | "views" | null>(
    null,
  );
  const [newCard, setNewCard] = useState<string | null>(null);
  const [drag, setDrag] = useState<Card | null>(null);
  const [drop, setDrop] = useState<string | null>(null);
  const action = useAction();
  const scroll = useRef<HTMLDivElement>(null);
  const previousCard = useRef<ReturnContext | undefined>(
    where.state?.boardRestore,
  );
  const restoredFocus = useRef<ReturnContext | undefined>(undefined);
  const scrollRestored = useRef<ReturnContext | undefined>(undefined);
  const columns = readable(columnsQuery) ?? [];
  const model = useCardView(
    scope,
    boardId,
    context?.workspaceList || (context && context.board !== boardId)
      ? ""
      : (context?.search ?? where.search),
    columns,
  );
  const {
    views,
    selected,
    filters,
    labels,
    milestones,
    people,
    filtered,
    cards,
    cardsQuery,
  } = model;
  const board = readable(boardQuery);
  const allCards = readable(all) ?? [];
  const boardCards = allCards.filter(
    (entry) => entry.board_id === boardId && !entry.archived_at,
  );
  const ready =
    cardsQuery.isSuccess &&
    columnsQuery.isSuccess &&
    views.views.isSuccess &&
    views.effective.isSuccess &&
    (filtered || !all.isPending);
  const empty = ready && cards?.length === 0;
  const noMatches = empty && (filtered || boardCards.length > 0);
  const root = workspacePath(props.tenancy, props.org, props.workspace);
  const boardUrl = `${root}/boards/${boardId}`;
  const refresh = () => refreshWorkspace(scope, `board:${boardId}`);
  const refreshAll = () => refreshWorkspace(scope);
  const currentReturn = (focus: string): ReturnContext =>
    context ?? {
      board: boardId,
      search: where.search,
      hash: where.hash,
      focus,
      scroll: scroll.current?.scrollLeft ?? 0,
    };
  const hasInspector = !!(card || cardLoading || cardError);
  useLayoutEffect(() => {
    if (hasInspector) {
      previousCard.current = context?.board === boardId ? context : undefined;
      return;
    }
    const restore = previousCard.current ?? where.state?.boardRestore;
    if (
      !restore ||
      !scroll.current ||
      !board ||
      !columnsQuery.isSuccess ||
      !cardsQuery.isSuccess
    )
      return;
    const target = document.getElementById(`board-card-${restore.focus}`);
    if (
      scrollRestored.current !== restore ||
      (target && restoredFocus.current !== restore)
    ) {
      scroll.current.scrollLeft = restore.scroll;
      scrollRestored.current = restore;
    }
    if (target && restoredFocus.current !== restore) {
      target.focus({ preventScroll: true });
      restoredFocus.current = restore;
      previousCard.current = undefined;
    }
  }, [
    hasInspector,
    context,
    boardId,
    board,
    columnsQuery.isSuccess,
    cardsQuery.isSuccess,
    columns,
    cards,
    where.state,
  ]);

  function changeView(view: string) {
    navigate(`${boardUrl}?view=${view}`, { replace: true });
  }
  function move(item: Card, to: Column) {
    if (!board) return;
    void action.run(async () => {
      try {
        await moveCard(scope, board, columns, boardCards, item, to);
      } finally {
        await refresh();
      }
    });
  }
  if (
    accessLost(boardQuery.error) ||
    accessLost(columnsQuery.error) ||
    accessLost(cardsQuery.error)
  )
    return (
      <ListPage className="product-page">
        <Link to={`${root}/boards`}>{t("boards.back")}</Link>
        <ErrorState
          error={boardQuery.error ?? columnsQuery.error ?? cardsQuery.error}
        />
      </ListPage>
    );
  if (!board)
    return (
      <ListPage className="product-page">
        {boardQuery.isPending ? (
          <SurfaceSkeleton kind="board" />
        ) : (
          <ErrorState
            error={boardQuery.error}
            again={() => void boardQuery.refetch()}
          />
        )}
      </ListPage>
    );
  return (
    <CanvasPage className="product-page board-page">
      <WorkBar title={<strong>{board.name}</strong>}>
        {writable && !!columns.length && (
          <Button
            size="sm"
            variant="primary"
            onClick={() =>
              setNewCard(
                columns.find(({ category }) => category === "backlog")?.id ??
                  "",
              )
            }
          >
            + {t("board.newCard")}
          </Button>
        )}
        <ActionMenu label={t("common.moreActions")}>
          <Button variant="quiet" onClick={() => setDialog("settings")}>
            {t("board.settings")}
          </Button>
          {writable && (
            <Button variant="quiet" onClick={() => setDialog("columns")}>
              {t("board.newColumn")}
            </Button>
          )}
        </ActionMenu>
      </WorkBar>
      <div className="board-layout" data-inspector={hasInspector || undefined}>
        <div className="board-work">
          <div className="sr-only">
            <RefreshCue
              active={
                columnsQuery.isFetching ||
                all.isFetching ||
                cardsQuery.isFetching
              }
            />
          </div>
          <CardViewToolbar
            model={model}
            changeParams={(params) =>
              navigate(`${boardUrl}?${params}`, { replace: true })
            }
            changeView={changeView}
            manage={() => setDialog("views")}
          />
          <ErrorState
            error={
              columnsQuery.error ??
              cardsQuery.error ??
              views.views.error ??
              views.effective.error ??
              action.error
            }
          />
          {(columnsQuery.isPending ||
            (cardsQuery.isPending &&
              !views.views.error &&
              !views.effective.error)) && <SurfaceSkeleton kind="board" />}
          {noMatches ? (
            <EmptyState variant="filtered" title={t("board.noMatching")}>
              <Button onClick={() => changeView("all")}>
                {t("common.clearFilters")}
              </Button>
            </EmptyState>
          ) : empty && !columns.length ? (
            <EmptyState variant="section" title={t("board.empty")} />
          ) : null}
          <div
            className="board-columns"
            aria-busy={columnsQuery.isFetching || cardsQuery.isFetching}
            ref={scroll}
            data-dragging={drag ? true : undefined}
            onDragOver={(event) => {
              if (!drag) return;
              const rect = event.currentTarget.getBoundingClientRect();
              const left = event.clientX - rect.left,
                right = rect.right - event.clientX;
              const edge = 32;
              if (left < edge)
                event.currentTarget.scrollLeft -= Math.ceil((edge - left) / 2);
              else if (right < edge)
                event.currentTarget.scrollLeft += Math.ceil((edge - right) / 2);
            }}
          >
            {columns.map((column) => {
              const entries =
                cards
                  ?.filter((item) => item.column_id === column.id)
                  .sort((a, b) => a.position - b.position) ?? [];
              const target = drag && drop === column.id;
              const legal = drag && canMove(drag, column);
              const needsGate =
                drag &&
                column.category === "blocked" &&
                ["ready", "active", "review"].includes(drag.category);
              return (
                <section
                  className="board-column ui-column"
                  key={column.id}
                  aria-label={t("board.columnNamed", { name: column.name })}
                  data-drop={target ? (legal ? "valid" : "invalid") : undefined}
                  onDragOver={(event) => {
                    if (!drag) return;
                    setDrop(column.id);
                    if (legal) {
                      event.preventDefault();
                      event.dataTransfer.dropEffect = "move";
                    } else event.dataTransfer.dropEffect = "none";
                    const lane =
                      event.currentTarget.querySelector<HTMLElement>(
                        ".column-cards",
                      );
                    if (lane) {
                      const bounds = lane.getBoundingClientRect();
                      if (event.clientY > bounds.bottom - 32)
                        lane.scrollTop += 12;
                      else if (event.clientY < bounds.top + 32)
                        lane.scrollTop -= 12;
                    }
                  }}
                  onDragLeave={(event) => {
                    if (
                      !(event.relatedTarget instanceof Node) ||
                      !event.currentTarget.contains(event.relatedTarget)
                    )
                      setDrop(null);
                  }}
                  onDrop={(event) => {
                    if (!drag) return;
                    event.preventDefault();
                    if (legal) move(drag, column);
                    setDrop(null);
                    setDrag(null);
                  }}
                >
                  <header>
                    <StatusIcon kind={column.category} />
                    <h2>{column.name}</h2>
                    <span className="column-count">{entries.length}</span>
                  </header>
                  {target && !legal && (
                    <p className="board-drop-status" role="status">
                      {needsGate
                        ? t("cardInspector.openDecisionGate")
                        : t("cardInspector.blockedMove", {
                            column: column.name,
                          })}
                    </p>
                  )}
                  <div className="column-cards">
                    {entries.map((item) => (
                      <CardFace
                        key={item.id}
                        scope={scope}
                        card={item}
                        cards={allCards}
                        cardsLoaded={!all.isPending}
                        labels={labels}
                        milestones={milestones}
                        people={people}
                        href={`${root}/cards/${item.id}`}
                        returnTo={() => currentReturn(item.id)}
                        open={open}
                        columns={columns}
                        writable={writable}
                        move={move}
                        select={card?.id === item.id}
                        dragged={drag?.id === item.id}
                        dragging={(entry) => {
                          setDrag(entry);
                          setDrop(null);
                        }}
                      />
                    ))}
                    {target && legal && (
                      <p className="board-drop-slot" role="status">
                        {t("cardInspector.moveToColumn", {
                          column: column.name,
                        })}
                      </p>
                    )}
                    {ready &&
                      !noMatches &&
                      !entries.length &&
                      !(target && legal) && (
                        <p className="column-empty">{t("board.noCards")}</p>
                      )}
                    {writable && column.category === "backlog" && (
                      <Button
                        variant="quiet"
                        className="column-add"
                        aria-label={t("board.addCardNamed", {
                          name: column.name,
                        })}
                        onClick={() => setNewCard(column.id)}
                      >
                        {t("board.addCard")}
                      </Button>
                    )}
                  </div>
                </section>
              );
            })}
          </div>
        </div>
        {hasInspector && (
          <InspectorFrame close={back}>
            {card && (
              <CardInspector
                key={card.id}
                scope={scope}
                account={account}
                board={board}
                columns={columns}
                card={card}
                cards={allCards}
                labels={labels}
                milestones={milestones}
                people={people}
                writable={writable && !card.archived_at}
                canManage={canManage}
                back={back}
                refresh={refreshAll}
                cardLink={(id) => `${root}/cards/${id}`}
                openCard={(id) => open(id, currentReturn(card.id))}
                boardReturn={currentReturn(card.id)}
              />
            )}
            {cardLoading && <Skeleton label={t("card.loading")} />}
            {!!cardError && (
              <>
                <Button variant="quiet" onClick={back}>
                  {t("board.back")}
                </Button>
                <ErrorState error={cardError} />
              </>
            )}
          </InspectorFrame>
        )}
      </div>
      <Dialog
        open={newCard !== null}
        close={() => setNewCard(null)}
        title={t("board.newCard")}
      >
        {newCard !== null && (
          <CreateCard
            scope={scope}
            board={board}
            columns={columns}
            cards={boardCards}
            close={() => setNewCard(null)}
            initial={newCard}
          />
        )}
      </Dialog>
      <Dialog
        open={dialog === "columns"}
        close={() => setDialog(null)}
        title={t("board.newColumn")}
      >
        {dialog === "columns" && (
          <AddColumn
            scope={scope}
            board={board}
            columns={columns}
            refresh={refresh}
            close={() => setDialog(null)}
          />
        )}
      </Dialog>
      <Dialog
        open={dialog === "settings"}
        close={() => setDialog(null)}
        title={t("board.settings")}
      >
        {dialog === "settings" && (
          <BoardSettings
            key={board.id}
            scope={scope}
            board={board}
            columns={columns}
            cards={boardCards}
            canWrite={writable}
            canManage={canManage}
            refresh={refreshAll}
          />
        )}
      </Dialog>
      <Dialog
        open={dialog === "views"}
        close={() => setDialog(null)}
        title={t("board.views")}
      >
        {dialog === "views" && (
          <SavedViewManager
            scope={scope}
            board={boardId}
            account={account}
            canWrite={writable}
            canManage={canManage}
            model={views}
            selected={selected}
            select={changeView}
            filters={filters}
          />
        )}
      </Dialog>
    </CanvasPage>
  );
}
