import type { DemoCardKey } from "../i18n/schema";

export const mechanismSteps = [0, 1, 2, 3] as const;
export type MechanismStep = (typeof mechanismSteps)[number];
export const mechanismInterval = 4800;

type MechanismState = { step: MechanismStep; autoplay: boolean };
type MechanismAction =
  | { type: "select"; step: MechanismStep }
  | { type: "elapsed"; step: MechanismStep }
  | { type: "toggle" };

export const initialMechanism: MechanismState = { step: 0, autoplay: true };

export function mechanismReducer(
  state: MechanismState,
  action: MechanismAction,
): MechanismState {
  switch (action.type) {
    case "select":
      return { step: action.step, autoplay: false };
    case "toggle":
      return { ...state, autoplay: !state.autoplay };
    case "elapsed":
      if (!state.autoplay || state.step !== action.step) return state;
      return {
        ...state,
        step: mechanismSteps[(state.step + 1) % mechanismSteps.length],
      };
  }
}

export const savedViews = ["all", "decisions", "subcards"] as const;
export type SavedView = (typeof savedViews)[number];

export function savedViewContent(view: SavedView): {
  cards: readonly DemoCardKey[];
  showSubcards: boolean;
  showArchive: boolean;
} {
  const all = view === "all";
  return {
    cards: all ? ["onboarding", "polish", "release"] : ["onboarding"],
    showSubcards: view === "subcards",
    showArchive: all,
  };
}
