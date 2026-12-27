import { cardListQuerySerializer } from "./card-views";
import { queryOptions, useQuery } from "@tanstack/react-query";
import { api, ApiError, required, type Schema } from "./session";
import {
  boardApi,
  cardApi,
  readable,
  workspaceApi,
  workspaceKey,
  type Scope,
} from "./workspace";

export const boardsOptions = (scope: Scope) =>
  queryOptions({
    queryKey: workspaceKey(scope, "boards"),
    queryFn: async ({ signal }) =>
      required(
        await api.GET(`${workspaceApi}/boards`, {
          params: { path: scope },
          signal,
        }),
      ),
  });
export const cardsOptions = (scope: Scope, includeArchived = false) =>
  queryOptions({
    queryKey: workspaceKey(scope, "cards", "all", includeArchived),
    queryFn: async ({ signal }) =>
      required(
        await api.GET(`${workspaceApi}/cards`, {
          params: { path: scope, query: { include_archived: includeArchived } },
          signal,
        }),
      ),
  });
// Keep unfiltered picker queries distinct from views and their effective defaults.
export const cardListKey = (scope: Scope, board: string | null) =>
  board
    ? workspaceKey(scope, "board", board, "cards")
    : workspaceKey(scope, "cards", "views");

type CardListQuery = NonNullable<
  import("../generated/browser-api").operations["list_cards"]["parameters"]["query"]
>;

export const cardListOptions = (
  scope: Scope,
  board: string | null,
  query: CardListQuery,
) =>
  queryOptions({
    queryKey: [...cardListKey(scope, board), query],
    queryFn: async ({ signal }) => {
      // Card lists accept one comma-separated value for each of their five array filters.
      const options = {
        signal,
        querySerializer: cardListQuerySerializer,
      } as const;
      return required(
        board
          ? await api.GET(`${boardApi}/cards`, {
              ...options,
              params: { path: { ...scope, board }, query },
            })
          : await api.GET(`${workspaceApi}/cards`, {
              ...options,
              params: { path: scope, query },
            }),
      );
    },
  });

export const cardOptions = (scope: Scope, card: string) =>
  queryOptions({
    queryKey: workspaceKey(scope, "cards", card),
    meta: { clearOnAccessLoss: true },
    queryFn: async ({ signal }) =>
      required(
        await api.GET(cardApi, {
          params: {
            path: { ...scope, card },
            query: { include_archived: true },
          },
          signal,
        }),
      ),
  });
export const boardOptions = (scope: Scope, board: string) =>
  queryOptions({
    queryKey: workspaceKey(scope, "board", board, "settings"),
    queryFn: async ({ signal }) =>
      required(
        await api.GET(boardApi, {
          params: { path: { ...scope, board } },
          signal,
        }),
      ),
  });
export const columnsOptions = (scope: Scope, board: string) =>
  queryOptions({
    queryKey: workspaceKey(scope, "board", board, "columns"),
    queryFn: async ({ signal }) =>
      required(
        await api.GET(`${boardApi}/columns`, {
          params: { path: { ...scope, board } },
          signal,
        }),
      ),
  });
export const labelsOptions = (scope: Scope) =>
  queryOptions({
    queryKey: workspaceKey(scope, "labels"),
    queryFn: async ({ signal }) =>
      required(
        await api.GET(`${workspaceApi}/labels`, {
          params: { path: scope },
          signal,
        }),
      ),
  });
export const milestonesOptions = (scope: Scope) =>
  queryOptions({
    queryKey: workspaceKey(scope, "milestones"),
    queryFn: async ({ signal }) =>
      required(
        await api.GET(`${workspaceApi}/milestones`, {
          params: { path: scope },
          signal,
        }),
      ),
  });
export const workspaceAgentsOptions = (scope: Scope) =>
  queryOptions({
    queryKey: workspaceKey(scope, "fleet", "agents"),
    meta: { clearOnAccessLoss: true },
    queryFn: async ({ signal }) =>
      required(
        await api.GET(`${workspaceApi}/agents`, {
          params: { path: scope },
          signal,
        }),
      ),
  });

export const machineAgentsOptions = (scope: Scope, machine: string) =>
  queryOptions({
    queryKey: workspaceKey(scope, "fleet", machine, "agents"),
    meta: { clearOnAccessLoss: true },
    queryFn: async ({ signal }) =>
      required(
        await api.GET(`${workspaceApi}/machines/{machine}/agents`, {
          params: { path: { ...scope, machine } },
          signal,
        }),
      ),
  });

export function usePeople(scope: Scope) {
  const roster = useQuery({
    queryKey: workspaceKey(scope, "roster"),
    queryFn: async ({ signal }) => {
      const members: Schema<"WorkspaceHuman">[] = [];
      let cursor: string | undefined;
      do {
        const page: Schema<"WorkspaceHumanRoster"> = required(
          await api.GET(`${workspaceApi}/members`, {
            params: {
              path: scope,
              query: { ...(cursor ? { cursor } : {}), limit: 100 },
            },
            signal,
          }),
        );
        members.push(...page.members);
        cursor = page.next_cursor ?? undefined;
      } while (cursor);
      return members;
    },
  });
  const fleetQuery = useQuery(workspaceAgentsOptions(scope));
  const fleet = (readable(fleetQuery) ?? []).map(({ machine, agents }) => ({
    machine,
    agents: agents ?? [],
    error: null as Error | null,
    pending: false,
  }));
  return {
    members: (readable(roster) ?? []).flatMap((member) =>
      member.principal_id
        ? [{ ...member, principal_id: member.principal_id }]
        : [],
    ),
    roster: readable(roster) ?? [],
    rosterPending: roster.isPending,
    rosterError: roster.error,
    refetchRoster: () => roster.refetch(),
    fleet,
    fleetPending: fleetQuery.isPending,
    fleetError: fleetQuery.error,
    refetchFleet: () => fleetQuery.refetch(),
    agents: fleet.flatMap(({ machine, agents }) =>
      agents.map((agent) => ({
        ...agent,
        machine_id: machine.machine_id,
        machine_kind: machine.kind,
      })),
    ),
    agentsReady: fleetQuery.isSuccess,
  };
}
export type People = ReturnType<typeof usePeople>;
export type Card = Schema<"Card">;
export type CardSnapshot = Schema<"CardSnapshot">;
export type Column = Schema<"Column">;
export type Board = Schema<"Board">;

export class RevisionConflict extends ApiError {
  readonly current: number | undefined;
  readonly detail: string | undefined;
  constructor(current?: number, detail?: string) {
    super(409);
    this.current = current;
    this.detail = detail;
  }
}
export function checkRevision(result: { response: Response; error?: unknown }) {
  if (result.response.status === 409) {
    const error = result.error;
    const current =
      error &&
      typeof error === "object" &&
      "current_revision" in error &&
      typeof error.current_revision === "number"
        ? error.current_revision
        : undefined;
    const detail =
      error &&
      typeof error === "object" &&
      "message" in error &&
      typeof error.message === "string"
        ? error.message
        : undefined;
    throw new RevisionConflict(current, detail);
  }
  if (!result.response.ok) throw new ApiError(result.response.status);
}
export function patchCard(
  scope: Scope,
  card: Card,
  patch: Schema<"CardPatch">,
) {
  return api
    .PATCH(cardApi, {
      params: { path: { ...scope, card: card.id } },
      body: { action: "update", expected_revision: card.revision, ...patch },
    })
    .then(checkRevision);
}
export function patchBoard(
  scope: Scope,
  board: Board,
  changes: Partial<Schema<"BoardFields">>,
) {
  return api
    .PATCH(boardApi, {
      params: { path: { ...scope, board: board.id } },
      body: {
        name: board.name,
        instructions: board.instructions ?? "",
        project_id: board.project_id ?? null,
        loop_guard_warning_override: board.loop_guard_warning_override ?? null,
        loop_guard_hard_stop_override:
          board.loop_guard_hard_stop_override ?? null,
        assigned_agent_attention:
          board.assigned_agent_attention ?? "only_mention",
        expected_revision: board.revision,
        ...changes,
      },
    })
    .then(checkRevision);
}
const transitions: Record<
  Schema<"ColumnCategory">,
  Schema<"ColumnCategory">[]
> = {
  backlog: ["ready", "cancelled"],
  // Entering blocked is a separate open-gate command, not an ordinary move.
  ready: ["backlog", "cancelled"],
  active: ["ready", "review", "done", "cancelled"],
  review: ["ready", "done", "cancelled"],
  blocked: ["ready", "backlog", "cancelled"],
  done: ["backlog"],
  cancelled: ["backlog"],
};
export function canMove(card: Card, to: Column) {
  return (
    !card.archived_at &&
    card.column_id !== to.id &&
    (card.category === to.category ||
      transitions[card.category].includes(to.category))
  );
}
export function nextPosition(cards: Card[], column: string) {
  return (
    Math.max(
      -1,
      ...cards
        .filter((card) => card.column_id === column)
        .map((card) => card.position),
    ) + 1
  );
}
export async function moveCard(
  scope: Scope,
  board: Board,
  columns: Column[],
  cards: Card[],
  card: Card,
  to: Column,
) {
  const from = columns.find(({ id }) => id === card.column_id);
  if (!from || !canMove(card, to)) return;
  const location = (column: Column) => ({
    board_id: board.id,
    column_id: column.id,
    expected_board_revision: board.revision,
    expected_column_revision: column.revision,
  });
  checkRevision(
    await api.POST(`${cardApi}/moves`, {
      params: { path: { ...scope, card: card.id } },
      body: {
        expected_revision: card.revision,
        from: location(from),
        to: location(to),
        position: nextPosition(cards, to.id),
      },
    }),
  );
}
