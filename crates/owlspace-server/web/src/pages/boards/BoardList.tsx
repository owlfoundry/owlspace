import { ListPage } from "../../components/layout/PageLayout";
import { boardViewNameLimit, scalarCount } from "../../api/text-limits";
import { ValidationError } from "../../i18n/validation-error";
import { WorkBar } from "../../shell/WorkBar";
import { useLocale } from "../../i18n/provider";
import { SurfaceSkeleton } from "../../components/ui/Loading";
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
  Icon,
  Input,
} from "../../components/ui";
import { field, useAction } from "../../components/ui/action";
import { workspacePath } from "../../routes";
import { type WorkspaceProps } from "../Workspace";
import { BoardSteps } from "./BoardGuides";

export function BoardList({
  scope,
  props,
  writable,
}: {
  scope: Scope;
  props: WorkspaceProps;
  writable: boolean;
}) {
  const { t } = useLocale();
  const boards = useQuery(boardsOptions(scope));
  const items = readable(boards);
  const empty = boards.isSuccess && items?.length === 0;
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
    <ListPage className="product-page board-directory">
      <WorkBar title={<strong>{t("nav.boards")}</strong>}>
        <div className="product-actions">
          {writable && !!items?.length && (
            <Button variant="primary" onClick={() => setCreate(true)}>
              {t("board.new")}
            </Button>
          )}
        </div>
      </WorkBar>
      <ErrorState error={boards.error} again={() => void boards.refetch()} />
      {boards.isPending && <SurfaceSkeleton kind="board" />}
      {empty &&
        (writable ? (
          <div className="empty-guide">
            <EmptyState
              icon="boards"
              title={t("board.noBoards")}
              detail={t("boardList.createABoardToOrganizeWorkInto")}
            >
              <Button variant="primary" onClick={() => setCreate(true)}>
                {t("board.create")}
              </Button>
            </EmptyState>
            <BoardSteps />
          </div>
        ) : (
          <EmptyState
            icon="boards"
            title={t("board.noBoards")}
            detail={t("boardList.boardsAppearHereWhenAColleagueCreates")}
          />
        ))}
      <ul className="board-index">
        {items?.map((board) => (
          <li key={board.id}>
            <Link to={`${base}/${board.id}`}>
              <span className="board-index-icon" aria-hidden="true">
                <Icon name="boards" />
              </span>
              <strong>{board.name}</strong>
              <span aria-hidden="true">→</span>
            </Link>
          </li>
        ))}
      </ul>
      <Dialog
        open={create}
        close={() => setCreate(false)}
        title={t("board.create")}
      >
        <form
          className="product-form"
          onSubmit={(event) => {
            event.preventDefault();
            const name = field(new FormData(event.currentTarget), "name");
            void action.run(async () => {
              if (scalarCount(name) > boardViewNameLimit)
                throw new ValidationError("board.nameLimit");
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
          <Field label={t("board.name")}>
            <Input name="name" autoFocus required />
          </Field>
          <ErrorState error={action.error} />
          <Button type="submit" variant="primary" disabled={action.pending}>
            {t("board.create")}
          </Button>
        </form>
      </Dialog>
    </ListPage>
  );
}
