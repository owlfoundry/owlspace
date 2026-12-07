import type { DemoCardKey, DemoColumn } from "../i18n/schema";

export const steps = [1, 2, 3] as const;
export type DemoStep = 0 | (typeof steps)[number];

export type Scenario = {
  step: DemoStep;
  selected: DemoCardKey;
  playing: boolean;
  pressing: boolean;
  outreachAssigned: boolean;
  researchDone: boolean;
};

export const initialScenario: Scenario = {
  step: 0,
  selected: "campaign",
  playing: true,
  pressing: false,
  outreachAssigned: false,
  researchDone: false,
};

export type ScenarioAction =
  | {
      type:
        "pause" | "resume" | "reset" | "tick" | "approve" | "finish" | "assign";
    }
  | { type: "select"; card: DemoCardKey }
  | { type: "jump"; step: (typeof steps)[number] };

export function scenarioReducer(
  state: Scenario,
  action: ScenarioAction,
): Scenario {
  switch (action.type) {
    case "pause":
      return state.playing
        ? { ...state, playing: false, pressing: false }
        : state;
    case "resume":
      return { ...state, playing: true };
    case "reset":
      return { ...initialScenario, playing: false };
    case "select":
      return {
        ...state,
        selected: action.card,
        playing: false,
        pressing: false,
      };
    case "jump":
      return {
        ...state,
        step: action.step,
        selected: action.step === 3 ? "research" : "campaign",
        researchDone: action.step === 3,
        playing: false,
        pressing: false,
      };
    case "approve":
      return state.step === 2
        ? { ...state, step: 3, playing: false, pressing: false }
        : state;
    case "finish":
      return state.researchDone
        ? state
        : { ...state, researchDone: true, playing: false, pressing: false };
    case "assign":
      return {
        ...state,
        outreachAssigned: true,
        playing: false,
        pressing: false,
      };
    case "tick": {
      // A queued tick cannot override a takeover. The press is a cue, not approval.
      if (!state.playing) return state;
      if (state.step === 2 && !state.pressing)
        return { ...state, pressing: true };
      const step = ([1, 2, 3, 0] as const)[state.step];
      return {
        ...state,
        step,
        pressing: false,
        selected: step === 3 ? "research" : "campaign",
        researchDone: step === 0 ? false : step === 3 || state.researchDone,
      };
    }
  }
}

export function scenarioColumns(
  state: Scenario,
): Record<DemoColumn, DemoCardKey[]> {
  return {
    ready: [
      ...(state.step === 0 ? (["campaign"] as const) : []),
      "report",
      ...(state.outreachAssigned ? [] : (["outreach"] as const)),
    ],
    active: [
      ...(state.step === 1 || state.step >= 3 ? (["campaign"] as const) : []),
      ...(state.researchDone ? [] : (["research"] as const)),
      ...(state.outreachAssigned ? (["outreach"] as const) : []),
    ],
    blocked: state.step === 2 ? ["campaign"] : [],
    done: [
      ...(state.researchDone ? (["research"] as const) : []),
      "interviews",
    ],
  };
}
