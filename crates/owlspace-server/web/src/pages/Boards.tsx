import { useQuery } from "@tanstack/react-query";
import { useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { Link, useLocation, useNavigate } from "react-router";
import { api, required, type Schema } from "../api/session";
import {
  boardsOptions,
  boardOptions,
  cardOptions,
  cardsOptions,
  cardListOptions,
  checkRevision,
  columnsOptions,
  canMove,
  labelsOptions,
  milestonesOptions,
  moveCard,
  nextPosition,
  usePeople,
  type Board,
  type Card,
  type CardSnapshot,
  type Column,
  type People,
} from "../api/boards";
import {
  accessLost,
  boardApi,
  categories,
  priorities,
  readable,
  titleCase,
  workspaceApi,
  type Scope,
} from "../api/workspace";
import { refreshWorkspace } from "../api/ws";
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
} from "../components/ui/Primitives";
import { StatusIcon } from "../components/ui/StatusIcon";
import { field, useAction } from "../components/ui/action";
import { workspacePath } from "../routes";
import {
  canManageWorkspace,
  isReadOnly,
  WorkspaceHeading,
  type WorkspaceProps,
} from "./Workspace";
import {
  CardNumber,
  Execution,
  MoveSelect,
  cardText,
} from "./boards/CardPresentation";
import { AddColumn, BoardSettings } from "./boards/BoardSettings";
import { CardInspector } from "./boards/CardInspector";
import {
  SavedViewManager,
  SavedViewSelect,
  useViews,
} from "./boards/SavedViews";

type ReturnContext = {
  board: string;
  search: string;
  focus: string;
  scroll: number;
  workspaceList?: boolean;
};
const terminal = (card: Card) =>
  card.category === "done" || card.category === "cancelled";
function CardFace({
  scope,
  card,
  cards,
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
}: {
  scope: Scope;
  card: Card;
  cards: Card[];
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
}) {
  const details = useQuery(cardOptions(scope, card.id));
  const snapshot = readable(details);
  if (accessLost(details.error)) return null;
  const blocked = snapshot?.prerequisite_ids.some((id) => {
    const match = cards.find((item) => item.id === id);
    return match && !terminal(match);
  });
  const tags = labels.filter(
    (label) => !label.archived_at && card.label_ids.includes(label.id),
  );
  const milestone = milestones.find(
    (milestone) => !milestone.archived_at && milestone.id === card.milestone_id,
  );
  const assignees = people.members.filter(({ principal_id }) =>
    snapshot?.assignee_principal_ids.includes(principal_id),
  );
  return (
    <article
      className="board-card"
      data-selected={select || undefined}
      draggable={writable && !snapshot?.blocking_gate}
      onDragStart={(event) => {
        if (!writable || snapshot?.blocking_gate) {
          event.preventDefault();
          return;
        }
        event.dataTransfer.setData("text/plain", card.id);
        event.dataTransfer.effectAllowed = "move";
        dragging(card);
      }}
      onDragEnd={() => dragging(null)}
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
        <CardNumber card={card} />
        <strong>{card.title}</strong>
      </Link>
      {snapshot?.blocking_gate ? (
        <div className="gate-cue">
          <StatusIcon kind="blocked" /> Decision needed
        </div>
      ) : blocked ? (
        <div>
          <span className="meta-pill">Waiting on prerequisite</span>
        </div>
      ) : null}
      {(card.priority !== "none" ||
        tags.length > 0 ||
        milestone ||
        card.sub_cards_total > 0) && (
        <div className="card-meta">
          {card.priority !== "none" && (
            <span className="meta-pill">
              {titleCase(card.priority)} priority
            </span>
          )}
          {tags.map((tag) => (
            <span className="meta-pill" key={tag.id}>
              {tag.name}
            </span>
          ))}
          {milestone && <span className="meta-pill">{milestone.name}</span>}
          {card.sub_cards_total > 0 && (
            <span className="meta-pill">
              {card.sub_cards_done}/{card.sub_cards_total} sub-cards
            </span>
          )}
        </div>
      )}
      {!!assignees.length && (
        <div className="card-assignees">
          {assignees.map((person) => (
            <span key={person.account_id}>
              <Avatar name={person.display_name} />
              {person.display_name}
            </span>
          ))}
        </div>
      )}
      <Execution card={card} people={people} />
      {writable && !snapshot?.blocking_gate && (
        <MoveSelect
          card={snapshot ?? card}
          columns={columns}
          move={(to) => move(snapshot ?? card, to)}
        />
      )}
    </article>
  );
}

function BoardList({
  scope,
  props,
  writable,
}: {
  scope: Scope;
  props: WorkspaceProps;
  writable: boolean;
}) {
  const boards = useQuery(boardsOptions(scope));
  const [create, setCreate] = useState(false);
  const action = useAction();
  const navigate = useNavigate();
  const base = workspacePath(
    props.tenancy,
    props.org,
    props.workspace,
    "boards",
  );
  return (
    <div className="product-page board-directory">
      <WorkspaceHeading
        title="Boards"
        detail={`Organize work in ${props.workspace.name}.`}
      >
        <div className="product-actions">
          <Link
            className="button button--secondary"
            to={`${base}?scope=workspace`}
          >
            All workspace cards
          </Link>
          {writable && (
            <Button variant="primary" onClick={() => setCreate(true)}>
              New Board
            </Button>
          )}
        </div>
      </WorkspaceHeading>
      <ErrorState error={boards.error} again={() => void boards.refetch()} />
      {boards.isPending && <Skeleton label="Loading Boards" />}
      {readable(boards)?.length === 0 && (
        <EmptyState
          title="No Boards yet"
          detail={
            writable
              ? "Create a Board to organize work into Columns and Cards."
              : "Boards appear here when a colleague creates them."
          }
        />
      )}
      <ul className="board-index">
        {readable(boards)?.map((board) => (
          <li key={board.id}>
            <Link to={`${base}/${board.id}`}>
              <span className="board-index-icon" aria-hidden="true">
                ▥
              </span>
              <strong>{board.name}</strong>
              <span aria-hidden="true">→</span>
            </Link>
          </li>
        ))}
      </ul>
      <Dialog open={create} close={() => setCreate(false)} title="Create Board">
        <form
          className="product-form"
          onSubmit={(event) => {
            event.preventDefault();
            const name = field(new FormData(event.currentTarget), "name");
            void action.run(async () => {
              const result = required(
                await api.POST(`${workspaceApi}/boards`, {
                  params: { path: scope },
                  body: { name },
                }),
              );
              await refreshWorkspace(scope, "workspace");
              navigate(`${base}/${result.id}`);
            });
          }}
        >
          <Field label="Board name">
            <Input name="name" autoFocus required maxLength={128} />
          </Field>
          <ErrorState error={action.error} />
          <Button type="submit" variant="primary" disabled={action.pending}>
            Create Board
          </Button>
        </form>
      </Dialog>
    </div>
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
          checkRevision(
            await api.POST(`${boardApi}/cards`, {
              params: { path: { ...scope, board: board.id } },
              body: {
                title: field(data, "title"),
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
      <Field label="Card title">
        <Input autoFocus required name="title" maxLength={256} />
      </Field>
      <Field label="Column">
        <Select name="column" defaultValue={initial}>
          {columns
            .filter((entry) => entry.category === "backlog")
            .map((entry) => (
              <option key={entry.id} value={entry.id}>
                {entry.name}
              </option>
            ))}
        </Select>
      </Field>
      <Field label="Priority">
        <Select name="priority">
          {priorities.map((value) => (
            <option key={value} value={value}>
              {titleCase(value)}
            </option>
          ))}
        </Select>
      </Field>
      <ErrorState error={action.error} />
      <Button type="submit" variant="primary" disabled={action.pending}>
        Create Card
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
  const ref = useRef<HTMLDialogElement>(null);
  useLayoutEffect(() => {
    const dialog = ref.current;
    if (!dialog) return;
    const viewport = matchMedia("(width < 820px)");
    const show = () => {
      dialog.close();
      if (viewport.matches) dialog.showModal();
      else dialog.show();
    };
    show();
    viewport.addEventListener("change", show);
    return () => {
      viewport.removeEventListener("change", show);
      dialog.close();
    };
  }, []);
  return (
    <dialog
      className="inspector-frame"
      aria-label="Card inspector"
      ref={ref}
      onCancel={(event) => {
        event.preventDefault();
        close();
      }}
    >
      <aside className="card-inspector" aria-label="Card details">
        {children}
      </aside>
    </dialog>
  );
}

function useCardView(
  scope: Scope,
  boardId: string | null,
  urlSearch: string,
  columns: Column[] | null,
) {
  const labels = readable(useQuery(labelsOptions(scope))) ?? [];
  const milestones = readable(useQuery(milestonesOptions(scope))) ?? [];
  const people = usePeople(scope);
  const views = useViews(scope, boardId);
  const params = new URLSearchParams(urlSearch);
  const selected = params.get("view") ?? "default";
  const actualColumn = columns?.find(({ id }) => id === params.get("column"));
  const category = !boardId
    ? categories.find((value) => value === params.get("category"))
    : actualColumn?.category;
  const priority = priorities.find((value) => value === params.get("priority"));
  const label = labels.find(({ id }) => id === params.get("label"));
  const milestone = milestones.find(({ id }) => id === params.get("milestone"));
  const assignee = people.members.find(
    ({ principal_id }) => principal_id === params.get("assignee"),
  );
  const search = params.get("q") ?? "";
  const view = readable(views.views)?.find(
    ({ id, board_id }) => id === selected && (board_id ?? null) === boardId,
  );
  const definition =
    selected === "default"
      ? readable(views.effective)?.definition
      : view?.definition;
  const filters: Schema<"SavedViewFilters"> = {
    ...definition?.filters,
    ...(category ? { categories: [category] } : null),
    ...(priority ? { priorities: [priority] } : null),
    ...(label ? { label_ids: [label.id] } : null),
    ...(milestone
      ? { milestone_mode: "ids", milestone_ids: [milestone.id] }
      : null),
    ...(assignee
      ? { assignee_mode: "ids", assignee_ids: [assignee.principal_id] }
      : null),
  };
  const local = !!(category || priority || label || milestone || assignee);
  const requestedView =
    view?.id ?? (selected === "default" ? "default" : undefined);
  const {
    categories: status,
    completed_within_days,
    has_open_gate,
    label_ids,
    priorities: priorityList,
    ...rest
  } = filters;
  const query = local
    ? {
        ...definition?.display,
        ...rest,
        ...(status == null ? {} : { categories: status }),
        ...(completed_within_days == null ? {} : { completed_within_days }),
        ...(has_open_gate == null ? {} : { has_open_gate }),
        ...(label_ids == null ? {} : { label_ids }),
        ...(priorityList == null ? {} : { priorities: priorityList }),
      }
    : requestedView
      ? { view_id: requestedView }
      : {};
  const cardsQuery = useQuery({
    ...cardListOptions(scope, boardId, query),
    enabled:
      selected === "default"
        ? !local || views.effective.isSuccess
        : selected === "all" || views.views.isSuccess,
  });
  const cards = readable(cardsQuery)?.filter(
    (item) =>
      (!actualColumn || item.column_id === actualColumn.id) &&
      (!search.trim() ||
        `${cardText(item)} ${item.title} ${item.description ?? ""}`
          .toLowerCase()
          .includes(search.trim().toLowerCase())),
  );
  return {
    params,
    boardId,
    columns,
    actualColumn,
    category,
    priority,
    label,
    milestone,
    assignee,
    search,
    view,
    filters,
    local,
    selected,
    views,
    labels,
    milestones,
    people,
    cardsQuery,
    cards,
  };
}

function CardViewToolbar({
  model,
  changeFilter,
  changeView,
  manage,
}: {
  model: ReturnType<typeof useCardView>;
  changeFilter: (_key: string, _value: string) => void;
  changeView: (_id: string) => void;
  manage: () => void;
}) {
  const {
    views,
    boardId,
    selected,
    search,
    local,
    columns,
    actualColumn,
    category,
    priority,
    label,
    milestone,
    assignee,
    labels,
    milestones,
    people,
  } = model;
  return (
    <div className="board-toolbar">
      <SavedViewSelect
        model={views}
        board={boardId}
        selected={selected}
        select={changeView}
      />
      <Field label="Search cards">
        <Input
          type="search"
          value={search}
          placeholder="Title or #number"
          onChange={(event) => changeFilter("q", event.currentTarget.value)}
        />
      </Field>
      <Button variant="quiet" onClick={manage}>
        Manage views
      </Button>
      <details className="board-filters" open={local || undefined}>
        <summary>Filters</summary>
        <div>
          {columns ? (
            <Field label="Filter by column">
              <Select
                value={actualColumn?.id ?? ""}
                onChange={(event) =>
                  changeFilter("column", event.currentTarget.value)
                }
              >
                <option value="">Any column</option>
                {columns.map((column) => (
                  <option key={column.id} value={column.id}>
                    {column.name}
                  </option>
                ))}
              </Select>
            </Field>
          ) : (
            <Field label="Filter by category">
              <Select
                value={category ?? ""}
                onChange={(event) =>
                  changeFilter("category", event.currentTarget.value)
                }
              >
                <option value="">Any category</option>
                {categories.map((value) => (
                  <option key={value} value={value}>
                    {titleCase(value)}
                  </option>
                ))}
              </Select>
            </Field>
          )}
          <Field label="Filter by priority">
            <Select
              value={priority ?? ""}
              onChange={(event) =>
                changeFilter("priority", event.currentTarget.value)
              }
            >
              <option value="">Any priority</option>
              {priorities.map((priority) => (
                <option key={priority} value={priority}>
                  {titleCase(priority)}
                </option>
              ))}
            </Select>
          </Field>
          <Field label="Filter by label">
            <Select
              value={label?.id ?? ""}
              onChange={(event) =>
                changeFilter("label", event.currentTarget.value)
              }
            >
              <option value="">Any label</option>
              {labels
                .filter((entry) => !entry.archived_at)
                .map((entry) => (
                  <option key={entry.id} value={entry.id}>
                    {entry.name}
                  </option>
                ))}
            </Select>
          </Field>
          <Field label="Filter by milestone">
            <Select
              value={milestone?.id ?? ""}
              onChange={(event) =>
                changeFilter("milestone", event.currentTarget.value)
              }
            >
              <option value="">Any milestone</option>
              {milestones
                .filter((entry) => !entry.archived_at)
                .map((entry) => (
                  <option key={entry.id} value={entry.id}>
                    {entry.name}
                  </option>
                ))}
            </Select>
          </Field>
          <Field label="Filter by assignee">
            <Select
              value={assignee?.principal_id ?? ""}
              onChange={(event) =>
                changeFilter("assignee", event.currentTarget.value)
              }
            >
              <option value="">Any assignee</option>
              {people.members.map((person) => (
                <option key={person.principal_id} value={person.principal_id}>
                  {person.display_name}
                </option>
              ))}
            </Select>
          </Field>
        </div>
      </details>
    </div>
  );
}

function BoardSurface({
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
  const previousCard = useRef<ReturnContext | undefined>(undefined);
  const columns = readable(columnsQuery) ?? [];
  const model = useCardView(
    scope,
    boardId,
    context?.workspaceList ? "" : (context?.search ?? where.search),
    columns,
  );
  const {
    params,
    views,
    selected,
    filters,
    labels,
    milestones,
    people,
    local,
    search,
    view,
    cards,
    cardsQuery,
  } = model;
  const board = readable(boardQuery);
  const allCards = readable(all) ?? [];
  const boardCards = allCards.filter(
    (entry) => entry.board_id === boardId && !entry.archived_at,
  );
  const root = workspacePath(props.tenancy, props.org, props.workspace);
  const boardUrl = `${root}/boards/${boardId}`;
  const refresh = () => refreshWorkspace(scope, `board:${boardId}`);
  const refreshAll = () => refreshWorkspace(scope);
  const currentReturn = (focus: string): ReturnContext =>
    context ?? {
      board: boardId,
      search: where.search,
      focus,
      scroll: scroll.current?.scrollLeft ?? 0,
    };
  const hasInspector = !!(card || cardLoading || cardError);
  useLayoutEffect(() => {
    if (hasInspector) {
      previousCard.current = context;
      return;
    }
    if (previousCard.current && scroll.current) {
      scroll.current.scrollLeft = previousCard.current.scroll;
      document
        .getElementById(`board-card-${previousCard.current.focus}`)
        ?.focus({ preventScroll: true });
    }
    previousCard.current = undefined;
  }, [hasInspector, context]);
  function changeFilter(key: string, value: string) {
    if (value) params.set(key, value);
    else params.delete(key);
    navigate(`${boardUrl}?${params}`, { replace: true });
  }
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
      <div className="product-page">
        <Link to={`${root}/boards`}>‹ Boards</Link>
        <ErrorState
          error={boardQuery.error ?? columnsQuery.error ?? cardsQuery.error}
        />
      </div>
    );
  if (!board)
    return (
      <div className="product-page">
        {boardQuery.isPending ? (
          <Skeleton label="Loading Board" />
        ) : (
          <ErrorState
            error={boardQuery.error}
            again={() => void boardQuery.refetch()}
          />
        )}
      </div>
    );
  return (
    <div className="product-page board-page">
      <div className="product-breadcrumb">
        <Link to={`${root}/boards`}>Boards</Link>
        <span aria-hidden="true">/</span>
        <span>{board.name}</span>
      </div>
      <WorkspaceHeading title={board.name} detail="Board workspace">
        <div className="product-actions">
          <Button onClick={() => setDialog("settings")}>Board settings</Button>
          {writable && (
            <Button onClick={() => setDialog("columns")}>New column</Button>
          )}
          {writable && !!columns.length && (
            <Button
              variant="primary"
              onClick={() =>
                setNewCard(
                  columns.find(({ category }) => category === "backlog")?.id ??
                    "",
                )
              }
            >
              New Card
            </Button>
          )}
        </div>
      </WorkspaceHeading>
      <div className="board-layout" data-inspector={hasInspector || undefined}>
        <div className="board-work">
          <CardViewToolbar
            model={model}
            changeFilter={changeFilter}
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
              !views.effective.error)) && (
            <Skeleton label="Loading Columns and Cards" />
          )}
          {cards?.length === 0 &&
            !all.isPending &&
            (boardCards.length > 0 || local || search.trim() || !!view ? (
              <EmptyState
                title="No cards match current filter"
                detail="Clear the filters to see all active Cards on this Board."
              >
                <Button onClick={() => changeView("all")}>Clear filters</Button>
              </EmptyState>
            ) : (
              <EmptyState
                title="This Board is empty"
                detail="Cards will appear in their workflow Columns."
              />
            ))}
          <div className="board-columns" ref={scroll}>
            {columns.map((column) => {
              const entries =
                cards
                  ?.filter((item) => item.column_id === column.id)
                  .sort((a, b) => a.position - b.position) ?? [];
              return (
                <section
                  className="board-column"
                  key={column.id}
                  aria-label={`${column.name} column`}
                  data-drop={drop === column.id || undefined}
                  onDragOver={(event) => {
                    if (drag && canMove(drag, column)) {
                      event.preventDefault();
                      event.dataTransfer.dropEffect = "move";
                      setDrop(column.id);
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
                    event.preventDefault();
                    if (drag && canMove(drag, column)) move(drag, column);
                    setDrop(null);
                    setDrag(null);
                  }}
                >
                  <header>
                    <StatusIcon kind={column.category} />
                    <h2>{column.name}</h2>
                    <span className="column-count">{entries.length}</span>
                  </header>
                  <div className="column-cards">
                    {entries.map((item) => (
                      <CardFace
                        key={item.id}
                        scope={scope}
                        card={item}
                        cards={allCards}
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
                        dragging={setDrag}
                      />
                    ))}
                    {cards && !entries.length && (
                      <p className="column-empty">No cards</p>
                    )}
                    {writable && column.category === "backlog" && (
                      <Button
                        variant="quiet"
                        className="column-add"
                        aria-label={`Add Card to ${column.name}`}
                        onClick={() => setNewCard(column.id)}
                      >
                        + Add Card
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
              />
            )}
            {cardLoading && <Skeleton label="Loading Card details" />}
            {!!cardError && (
              <>
                <Button variant="quiet" onClick={back}>
                  Back to Board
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
        title="New Card"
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
        title="New column"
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
        title="Board settings"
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
        title="Manage Saved Views"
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
    </div>
  );
}

function WorkspaceCards({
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
  const where = useLocation();
  const navigate = useNavigate();
  const [manage, setManage] = useState(false);
  const root = workspacePath(props.tenancy, props.org, props.workspace);
  const base = `${root}/boards`;
  const boardList = useQuery(boardsOptions(scope));
  const boards = readable(boardList) ?? [];
  const model = useCardView(scope, null, where.search, null);
  const { cards, cardsQuery, params, selected, search, local, view, views } =
    model;
  const allCards = useQuery({
    ...cardsOptions(scope),
    enabled: cards?.length === 0,
  });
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
  function changeFilter(key: string, value: string) {
    if (value) params.set(key, value);
    else params.delete(key);
    navigate(`${base}?${params}`, { replace: true });
  }
  const changeView = (id: string) =>
    navigate(`${base}?scope=workspace&view=${id}`, { replace: true });
  return (
    <div className="product-page workspace-cards-page">
      <div className="product-breadcrumb">
        <Link to={base}>Boards</Link>
        <span aria-hidden="true">/</span>
        <span>Workspace cards</span>
      </div>
      <WorkspaceHeading
        title="All workspace cards"
        detail={`Browse Cards across the Boards in ${props.workspace.name}.`}
      >
        <Field label="Board scope">
          <Select
            value="workspace"
            onChange={(event) =>
              navigate(`${base}/${event.currentTarget.value}`)
            }
          >
            <option value="workspace">All workspace cards</option>
            {boards.map((board) => (
              <option key={board.id} value={board.id}>
                {board.name}
              </option>
            ))}
          </Select>
        </Field>
      </WorkspaceHeading>
      <CardViewToolbar
        model={model}
        changeFilter={changeFilter}
        changeView={changeView}
        manage={() => setManage(true)}
      />
      <ErrorState
        error={
          cardsQuery.error ??
          boardList.error ??
          model.views.effective.error ??
          model.views.views.error
        }
      />
      {((!cards &&
        !cardsQuery.error &&
        !views.views.error &&
        !views.effective.error) ||
        (cards?.length === 0 && allCards.isPending)) && (
        <Skeleton label="Loading Workspace Cards" />
      )}
      {cards?.length === 0 &&
        !allCards.isPending &&
        ((readable(allCards)?.length ?? 0) > 0 ||
        search.trim() ||
        local ||
        view ? (
          <EmptyState
            title="No cards match current filter"
            detail="Clear the filters to see all active Cards in this Workspace."
          >
            <Button onClick={() => changeView("all")}>Clear filters</Button>
          </EmptyState>
        ) : (
          <EmptyState
            title="No Cards yet"
            detail="Create a Card in any Board to see it here."
          >
            <Link to={base}>Browse Boards</Link>
          </EmptyState>
        ))}
      {!!cards?.length && (
        <ul className="workspace-card-rows" aria-label="Workspace Cards">
          {cards.map((entry) => {
            const board = boards.find(({ id }) => id === entry.board_id);
            return (
              <li key={entry.id}>
                <span
                  className="workspace-card-status"
                  aria-label={titleCase(entry.category)}
                >
                  <StatusIcon kind={entry.category} />
                </span>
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
                      focus: entry.id,
                      scroll: 0,
                      workspaceList: true,
                    });
                  }}
                >
                  <CardNumber card={entry} />
                  <strong>{entry.title}</strong>
                </Link>
                {board && (
                  <Link
                    className="workspace-card-board"
                    to={`${base}/${board.id}`}
                  >
                    {board.name}
                  </Link>
                )}
                <span className="workspace-card-priority">
                  {entry.priority === "none" ? "—" : titleCase(entry.priority)}
                </span>
              </li>
            );
          })}
        </ul>
      )}
      <Dialog
        open={manage}
        close={() => setManage(false)}
        title="Manage Saved Views"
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
    </div>
  );
}

export function Boards({
  props,
  section,
  reference,
  account,
}: {
  props: WorkspaceProps;
  section: "boards" | "cards";
  reference: string | undefined;
  account: string;
}) {
  const { org, workspace, tenancy } = props;
  const scope = { org: org.organization_id, workspace: workspace.workspace_id };
  const navigate = useNavigate();
  const where = useLocation();
  const root = workspacePath(tenancy, org, workspace);
  const writable =
    !isReadOnly(org, workspace) && workspace.effective_role !== "viewer";
  const canManage = writable && canManageWorkspace(org, workspace);
  const cardQuery = useQuery({
    ...cardOptions(scope, reference ?? ""),
    enabled: section === "cards" && !!reference,
  });
  const card = section === "cards" ? readable(cardQuery) : undefined;
  const context =
    section === "cards" && where.state && typeof where.state === "object"
      ? (where.state as { boardReturn?: ReturnContext }).boardReturn
      : undefined;
  const boardId =
    section === "boards"
      ? reference
      : (card?.board_id ??
        (accessLost(cardQuery.error) ? undefined : context?.board));
  const back = () => {
    if (context?.workspaceList) {
      navigate(`${root}/boards${context.search}`, {
        replace: true,
        state: { workspaceCardFocus: context.focus },
      });
      return;
    }
    navigate(
      boardId
        ? `${root}/boards/${boardId}${context?.search ?? ""}`
        : `${root}/boards`,
      { replace: true },
    );
  };
  const open = (id: string, boardReturn: ReturnContext) =>
    navigate(`${root}/cards/${id}`, { state: { boardReturn } });
  if (!boardId)
    return section === "boards" ? (
      new URLSearchParams(where.search).get("scope") === "workspace" ? (
        <WorkspaceCards
          props={props}
          scope={scope}
          account={account}
          writable={writable}
          canManage={canManage}
          open={open}
        />
      ) : (
        <BoardList scope={scope} props={props} writable={writable} />
      )
    ) : (
      <div className="product-page">
        <Link to={`${root}/boards`}>‹ Boards</Link>
        {cardQuery.isPending ? (
          <Skeleton label="Loading Card" />
        ) : (
          <ErrorState
            error={cardQuery.error}
            again={() => void cardQuery.refetch()}
          />
        )}
      </div>
    );
  return (
    <BoardSurface
      key={boardId}
      props={props}
      scope={scope}
      boardId={boardId}
      card={card}
      account={account}
      writable={writable}
      canManage={canManage}
      context={context}
      back={back}
      open={open}
      cardLoading={section === "cards" && cardQuery.isPending}
      cardError={section === "cards" && !card ? cardQuery.error : undefined}
    />
  );
}
