import { useLocale } from "../i18n/provider";
import { useQuery } from "@tanstack/react-query";
import { Link, Navigate, useLocation, useNavigate } from "react-router";
import { boardsOptions, cardOptions } from "../api/boards";
import { accessLost, readable } from "../api/workspace";
import { ErrorState, Skeleton } from "../components/ui";
import { workspacePath } from "../routes";
import {
  canManageWorkspace,
  isReadOnly,
  type WorkspaceProps,
} from "./Workspace";
import { type ReturnContext } from "./boards/cardNavigation";
import { WorkspaceCards } from "./boards/WorkspaceCardsList";
import { BoardList } from "./boards/BoardList";
import { BoardSurface } from "./boards/BoardColumns";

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
  const { t } = useLocale();
  const { org, workspace, tenancy } = props;
  const scope = { org: org.organization_id, workspace: workspace.workspace_id };
  const navigate = useNavigate();
  const where = useLocation();
  const root = workspacePath(tenancy, org, workspace);
  const writable =
    !isReadOnly(org, workspace) && workspace.effective_role !== "viewer";
  const canManage = writable && canManageWorkspace(org, workspace);
  const landing =
    section === "boards" &&
    !reference &&
    new URLSearchParams(where.search).get("scope") !== "workspace";
  const primary = useQuery({ ...boardsOptions(scope), enabled: landing });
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
  const first = landing ? readable(primary)?.[0] : undefined;
  if (
    first &&
    !(
      where.state &&
      typeof where.state === "object" &&
      "boardDirectory" in where.state
    )
  )
    return <Navigate replace to={`${root}/boards/${first.id}`} />;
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
        <Link to={`${root}/boards`}>{t("boards.back")}</Link>
        {cardQuery.isPending ? (
          <Skeleton label={t("boards.loadingCard")} />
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
