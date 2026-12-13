import { useQuery } from "@tanstack/react-query";
import { useLayoutEffect, useRef, useState } from "react";
import { Link, useLocation, useNavigate } from "react-router";
import { boardsOptions, cardsOptions } from "../../api/boards";
import { readable, titleCase, type Scope } from "../../api/workspace";
import {
  Button,
  Dialog,
  EmptyState,
  ErrorState,
  Skeleton,
  Combobox,
} from "../../components/ui";
import { StatusIcon } from "../../components/ui/StatusIcon";
import { workspacePath } from "../../routes";
import { WorkspaceHeading, type WorkspaceProps } from "../Workspace";
import { CardNumber } from "./CardPresentation";
import { SavedViewManager } from "./SavedViews";
import { type ReturnContext } from "./cardNavigation";
import { useCardView, CardViewToolbar } from "./BoardToolbar";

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
      <WorkspaceHeading
        title="All workspace cards"
        detail={`Browse Cards across the Boards in ${props.workspace.name}.`}
      >
        {boards.length > 0 && (
          <Combobox
            aria-label="Go to Board"
            value=""
            placeholder="Go to Board…"
            options={boards.map((board) => ({
              value: board.id,
              label: board.name,
            }))}
            onValueChange={(next) => navigate(`${base}/${next}`)}
          />
        )}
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
