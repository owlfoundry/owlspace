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
      if (state.step === 2)
        return { ...state, step: 3, pressing: false, selected: "campaign" };
      if (state.step === 3 && !state.researchDone)
        return { ...state, researchDone: true, selected: "research" };
      const step = state.step === 3 ? 0 : state.step === 0 ? 1 : 2;
      return {
        ...state,
        step,
        pressing: false,
        selected: "campaign",
        researchDone: step !== 0 && state.researchDone,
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

export function scenarioAgent(state: Scenario, card: DemoCardKey) {
  if (card === "research") return "scout";
  if (
    (card === "campaign" && state.step !== 0) ||
    (card === "outreach" && state.outreachAssigned)
  )
    return "scribe";
}

export function scenarioRuntime(state: Scenario) {
  const scribe = state.outreachAssigned
    ? "outreach"
    : state.step === 0
      ? "ready"
      : state.step === 1
        ? "drafting"
        : state.step === 2
          ? "waiting"
          : "revising";
  const scout = state.researchDone
    ? "handoff"
    : state.step >= 2
      ? "writing"
      : "reviewing";
  return {
    scribe: {
      activity: scribe,
      status:
        scribe === "ready"
          ? "ready"
          : scribe === "waiting"
            ? "waiting"
            : "running",
      card: state.outreachAssigned ? "outreach" : "campaign",
    },
    scout: {
      activity: scout,
      status: scout === "handoff" ? "ready" : "running",
      card: "research",
    },
  } as const;
}
