import type { DemoCardKey, DemoColumn } from "../i18n/schema";

export const steps = [1, 2, 3] as const;
export type DemoStep = 0 | (typeof steps)[number];
export type DemoView = "board" | "inbox" | "channel" | "dm";
const inboxIds = ["gate", "channelMention", "dmReply", "update"] as const;
export type DemoInboxId = (typeof inboxIds)[number];

export type Scenario = {
  step: DemoStep;
  view: DemoView;
  selected: DemoCardKey;
  playing: boolean;
  pressing: boolean;
  outreachAssigned: boolean;
  researchDone: boolean;
  doneInbox: readonly DemoInboxId[];
  channelRead: boolean;
};

export const initialScenario: Scenario = {
  step: 0,
  view: "board",
  selected: "campaign",
  playing: true,
  pressing: false,
  outreachAssigned: false,
  researchDone: false,
  doneInbox: [],
  channelRead: false,
};

export type ScenarioAction =
  | {
      type:
        | "pause"
        | "resume"
        | "reset"
        | "tick"
        | "approve"
        | "finish"
        | "assign"
        | "restoreInbox";
    }
  | { type: "select"; card: DemoCardKey }
  | { type: "openCard"; card: DemoCardKey }
  | { type: "navigate"; view: DemoView }
  | { type: "toggleInbox"; id: DemoInboxId }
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
      return { ...state, view: "board", playing: true };
    case "reset":
      return { ...initialScenario, playing: false };
    case "navigate":
      return {
        ...state,
        view: action.view,
        channelRead: state.channelRead || action.view === "channel",
        playing: false,
        pressing: false,
      };
    case "select":
    case "openCard":
      return {
        ...state,
        view: "board",
        selected: action.card,
        playing: false,
        pressing: false,
      };
    case "toggleInbox":
      return {
        ...state,
        doneInbox: state.doneInbox.includes(action.id)
          ? state.doneInbox.filter((id) => id !== action.id)
          : [...state.doneInbox, action.id],
        playing: false,
        pressing: false,
      };
    case "restoreInbox":
      return {
        ...state,
        doneInbox: [],
        playing: false,
        pressing: false,
      };
    case "jump":
      return {
        ...state,
        view: "board",
        step: action.step,
        selected: action.step === 3 ? "research" : "campaign",
        researchDone: action.step === 3,
        doneInbox:
          action.step === 2
            ? state.doneInbox.filter((id) => id !== "gate")
            : state.doneInbox,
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
      // A queued tick cannot override a takeover or pull the visitor out of Inbox/Channel/DM.
      if (!state.playing || state.view !== "board") return state;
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
        doneInbox:
          step === 2
            ? state.doneInbox.filter((id) => id !== "gate")
            : state.doneInbox,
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

export function scenarioCardColumn(
  state: Scenario,
  card: DemoCardKey,
): DemoColumn {
  const columns = scenarioColumns(state);
  return (Object.keys(columns) as DemoColumn[]).find((key) =>
    columns[key].includes(card),
  )!;
}

export function scenarioInboxItems(state: Scenario): readonly DemoInboxId[] {
  return state.step === 2 ? inboxIds : inboxIds.filter((id) => id !== "gate");
}

export function scenarioInboxIds(state: Scenario): DemoInboxId[] {
  return scenarioInboxItems(state).filter(
    (id) => !state.doneInbox.includes(id),
  );
}

export function scenarioInboxBadge(state: Scenario) {
  const ids = scenarioInboxIds(state);
  return {
    count: ids.length,
    hasGate: state.step === 2,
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
