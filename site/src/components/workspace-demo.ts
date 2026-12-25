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
  polishAssigned: boolean;
  feedbackDone: boolean;
  doneInbox: readonly DemoInboxId[];
  channelRead: boolean;
};

export const initialScenario: Scenario = {
  step: 0,
  view: "board",
  selected: "onboarding",
  playing: true,
  pressing: false,
  polishAssigned: false,
  feedbackDone: false,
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
        selected: action.step === 3 ? "feedback" : "onboarding",
        feedbackDone: action.step === 3,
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
      return state.feedbackDone
        ? state
        : { ...state, feedbackDone: true, playing: false, pressing: false };
    case "assign":
      return {
        ...state,
        polishAssigned: true,
        playing: false,
        pressing: false,
      };
    case "tick": {
      // A queued tick cannot override a takeover or pull the visitor out of Inbox/Channel/DM.
      if (!state.playing || state.view !== "board") return state;
      if (state.step === 2 && !state.pressing)
        return { ...state, pressing: true };
      if (state.step === 2)
        return { ...state, step: 3, pressing: false, selected: "onboarding" };
      if (state.step === 3 && !state.feedbackDone)
        return { ...state, feedbackDone: true, selected: "feedback" };
      const step = state.step === 3 ? 0 : state.step === 0 ? 1 : 2;
      return {
        ...state,
        step,
        pressing: false,
        selected: "onboarding",
        feedbackDone: step !== 0 && state.feedbackDone,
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
      ...(state.step === 0 ? (["onboarding"] as const) : []),
      "release",
      ...(state.polishAssigned ? [] : (["polish"] as const)),
    ],
    active: [
      ...(state.step === 1 || state.step >= 3 ? (["onboarding"] as const) : []),
      ...(state.feedbackDone ? [] : (["feedback"] as const)),
      ...(state.polishAssigned ? (["polish"] as const) : []),
    ],
    blocked: state.step === 2 ? ["onboarding"] : [],
    done: [...(state.feedbackDone ? (["feedback"] as const) : []), "brand"],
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

export type DemoSpeaker = "maya" | "space" | "you";
export type DemoQuoteKey =
  | "channelInviteProposal"
  | "channelInviteLinked"
  | "channelInviteApproved"
  | "channelFeedbackPinned"
  | "channelReleaseWorking"
  | "channelReleaseReady"
  | "dmOnboardingQueued"
  | "dmOnboardingWaiting"
  | "dmOnboardingResumed"
  | "dmInviteReply"
  | "dmPolishAssigned";

export type ConversationMessage = {
  speaker: DemoSpeaker;
  quote: DemoQuoteKey;
};

export type ConversationThread = {
  view: "channel" | "dm";
  card: DemoCardKey;
  messages: readonly ConversationMessage[];
};

export type LinkedThreadState = {
  view: "channel" | "dm";
  card: DemoCardKey;
  speaker: Exclude<DemoSpeaker, "you">;
  quote: DemoQuoteKey;
};

export function scenarioConversationThreads(
  state: Scenario,
  view: "channel" | "dm",
): readonly ConversationThread[] {
  if (view === "dm") {
    return [
      {
        view: "dm",
        card: "onboarding",
        messages: [
          {
            speaker: "space",
            quote:
              state.step === 2
                ? "dmOnboardingWaiting"
                : state.step >= 3
                  ? "dmOnboardingResumed"
                  : "dmOnboardingQueued",
          },
          { speaker: "you", quote: "dmInviteReply" },
        ],
      },
      ...(state.polishAssigned
        ? ([
            {
              view: "dm",
              card: "polish",
              messages: [{ speaker: "space", quote: "dmPolishAssigned" }],
            },
          ] as const)
        : []),
    ];
  }
  return [
    {
      view: "channel",
      card: "onboarding",
      messages: [
        { speaker: "maya", quote: "channelInviteProposal" },
        ...(state.step >= 1
          ? ([{ speaker: "space", quote: "channelInviteLinked" }] as const)
          : []),
        ...(state.step >= 3
          ? ([{ speaker: "maya", quote: "channelInviteApproved" }] as const)
          : []),
      ],
    },
    ...(state.feedbackDone
      ? ([
          {
            view: "channel",
            card: "feedback",
            messages: [{ speaker: "space", quote: "channelFeedbackPinned" }],
          },
        ] as const)
      : []),
    {
      view: "channel",
      card: "release",
      messages: [
        {
          speaker: "space",
          quote: state.feedbackDone
            ? "channelReleaseReady"
            : "channelReleaseWorking",
        },
      ],
    },
  ];
}

export function scenarioLinkedThread(
  state: Scenario,
): LinkedThreadState | null {
  const targetView = state.selected === "polish" ? "dm" : "channel";
  const thread = scenarioConversationThreads(state, targetView).find(
    (entry) => entry.card === state.selected,
  );
  if (!thread) return null;
  for (let index = thread.messages.length - 1; index >= 0; index -= 1) {
    const message = thread.messages[index]!;
    if (message.speaker !== "you") {
      return {
        view: thread.view,
        card: thread.card,
        speaker: message.speaker,
        quote: message.quote,
      };
    }
  }
  return null;
}

export function scenarioAgent(state: Scenario, card: DemoCardKey) {
  if (card === "feedback") return "scout";
  if (
    (card === "onboarding" && state.step !== 0) ||
    (card === "polish" && state.polishAssigned)
  )
    return "builder";
}

export function scenarioRuntime(state: Scenario) {
  const builder = state.polishAssigned
    ? "polish"
    : state.step === 0
      ? "ready"
      : state.step === 1
        ? "drafting"
        : state.step === 2
          ? "waiting"
          : "revising";
  const scout = state.feedbackDone
    ? "handoff"
    : state.step >= 2
      ? "writing"
      : "reviewing";
  return {
    builder: {
      activity: builder,
      status:
        builder === "ready"
          ? "ready"
          : builder === "waiting"
            ? "waiting"
            : "running",
      card: state.polishAssigned ? "polish" : "onboarding",
    },
    scout: {
      activity: scout,
      status: scout === "handoff" ? "ready" : "running",
      card: "feedback",
    },
  } as const;
}

export const releaseVersion = "v2.4";
export const subcardProgress = "2/3";
export const demoCards = {
  release: { id: "#24", owner: "nora", priority: "medium", swatch: "violet" },
  polish: { id: "#19", owner: "leo", priority: "high", swatch: "blue" },
  feedback: {
    id: "#15",
    owner: "scout",
    priority: "medium",
    swatch: "indigo",
    machine: "dev-box",
    file: "feedback-notes.md v2",
  },
  onboarding: {
    id: "#21",
    owner: "builder",
    priority: "urgent",
    swatch: "teal",
    machine: "macbook-pro",
    file: "onboarding-spec.md v3",
  },
  brand: {
    id: "#12",
    owner: "leo",
    priority: "low",
    swatch: "emerald",
    file: "brand-kit.zip v1",
  },
} as const;
