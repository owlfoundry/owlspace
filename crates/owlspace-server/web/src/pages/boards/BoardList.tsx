import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { Link, useNavigate } from "react-router";
import { api, required } from "../../api/session";
import { boardsOptions } from "../../api/boards";
import { readable, workspaceApi, type Scope } from "../../api/workspace";
import { refreshWorkspace } from "../../api/ws";
import {
  Button,
  Dialog,
  EmptyState,
  ErrorState,
  Field,
  Input,
  Skeleton,
} from "../../components/ui";
import { field, useAction } from "../../components/ui/action";
import { workspacePath } from "../../routes";
import { WorkspaceHeading, type WorkspaceProps } from "../Workspace";

export function BoardList({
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
