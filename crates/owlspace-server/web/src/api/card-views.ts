import type { Schema } from "./session";

export const cardListQuerySerializer = {
  array: { style: "form", explode: false },
} as const;

type View = Schema<"SavedView">;
type Definition = View["definition"];

export function resolveCardView(
  selected: string,
  boardId: string | null,
  views: readonly View[],
  effective: Definition | undefined,
) {
  if (selected === "default")
    return {
      selected: "default",
      requestedView: "default",
      view: undefined,
      definition: effective,
    };
  const view =
    selected === "all"
      ? undefined
      : views.find(
          (item) => item.id === selected && (item.board_id ?? null) === boardId,
        );
  return {
    selected: view?.id ?? "all",
    requestedView: view?.id,
    view,
    definition: view?.definition,
  };
}

export function pickedValues<T extends string>(
  raw: string | null,
  available: readonly T[],
): T[] {
  const values = new Set(raw?.split(",") ?? []);
  return available.filter((value) => values.has(value));
}
