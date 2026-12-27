import type { People } from "../../api/boards";
import type { Schema } from "../../api/session";
import { agentDmUnavailable, existingAgentDm } from "../fleet/agent-dm";

export type HumanDmReasonKey =
  "runtime.messageReadOnly" | "discussions.dmRosterRequired";

export type AgentDmReasonKey =
  | NonNullable<ReturnType<typeof agentDmUnavailable>>
  | "discussions.agentDmViewerRestricted"
  | "discussions.agentDmNoDispatch";

export function existingHumanDm(
  channels: readonly Schema<"ChannelSummary">[],
  account: string,
  peerAccountId: string,
) {
  return channels.find(
    (channel) =>
      channel.kind === "human_dm" &&
      ((channel.human_low_account_id === account &&
        channel.human_high_account_id === peerAccountId) ||
        (channel.human_high_account_id === account &&
          channel.human_low_account_id === peerAccountId)),
  );
}

export type HumanDmState =
  | { kind: "self" }
  | {
      kind: "existing";
      channel: Schema<"ChannelSummary">;
      viewOnly: boolean;
    }
  | { kind: "start" }
  | { kind: "unavailable"; reasonKey: HumanDmReasonKey };

export function humanDmState({
  person,
  account,
  channels,
  readOnly,
  callerRostered,
}: {
  person: Pick<Schema<"WorkspaceHuman">, "account_id">;
  account: string;
  channels: readonly Schema<"ChannelSummary">[];
  readOnly: boolean;
  callerRostered: boolean;
}): HumanDmState {
  if (person.account_id === account) return { kind: "self" };
  const existing = existingHumanDm(channels, account, person.account_id);
  if (existing) {
    return {
      kind: "existing",
      channel: existing,
      viewOnly:
        readOnly ||
        !callerRostered ||
        Boolean(existing.archived_at) ||
        existing.can_send !== true,
    };
  }
  if (readOnly)
    return { kind: "unavailable", reasonKey: "runtime.messageReadOnly" };
  if (!callerRostered)
    return { kind: "unavailable", reasonKey: "discussions.dmRosterRequired" };
  return { kind: "start" };
}

export type AgentDmAvailability = "ready" | "queued" | "unavailable";

export type AgentDmState =
  | {
      kind: "existing";
      channel: Schema<"ChannelSummary">;
      viewOnly: boolean;
      availability: AgentDmAvailability;
      reasonKey?: AgentDmReasonKey | undefined;
    }
  | {
      kind: "start";
      availability: "ready" | "queued";
    }
  | {
      kind: "unavailable";
      availability: "unavailable";
      reasonKey: AgentDmReasonKey;
    };

export function agentDmState({
  agent,
  account,
  channels,
  readOnly,
  workspaceWrite,
}: {
  agent: Schema<"AgentRegistration">;
  account: string;
  channels: readonly Schema<"ChannelSummary">[];
  readOnly: boolean;
  workspaceWrite: boolean;
}): AgentDmState {
  const existing = workspaceWrite
    ? existingAgentDm(channels, account, agent.agent_id)
    : undefined;
  let reasonKey: AgentDmReasonKey | undefined;
  if (!workspaceWrite && !readOnly) {
    reasonKey = "discussions.agentDmViewerRestricted";
  } else {
    reasonKey = agentDmUnavailable(agent, { readOnly });
    if (!reasonKey && agent.dispatch_eligible === false) {
      reasonKey = "discussions.agentDmNoDispatch";
    }
  }
  const availability: AgentDmAvailability = reasonKey
    ? "unavailable"
    : agent.presence === "online" || agent.presence === "busy"
      ? "ready"
      : "queued";

  if (existing) {
    return {
      kind: "existing",
      channel: existing,
      viewOnly:
        Boolean(reasonKey) ||
        Boolean(existing.archived_at) ||
        existing.can_send !== true,
      availability,
      reasonKey,
    };
  }
  if (reasonKey) {
    return {
      kind: "unavailable",
      availability: "unavailable",
      reasonKey,
    };
  }
  return {
    kind: "start",
    availability: availability === "ready" ? "ready" : "queued",
  };
}

export function sortMembers(
  roster: readonly People["roster"][number][],
  account: string,
) {
  return [...roster].sort((left, right) => {
    const leftOnline = left.presence === "online" ? 0 : 1;
    const rightOnline = right.presence === "online" ? 0 : 1;
    if (leftOnline !== rightOnline) return leftOnline - rightOnline;
    const leftSelf = left.account_id === account ? 1 : 0;
    const rightSelf = right.account_id === account ? 1 : 0;
    if (leftSelf !== rightSelf) return leftSelf - rightSelf;
    return left.display_name.localeCompare(right.display_name);
  });
}

export function sortAgents(
  agents: readonly People["agents"][number][],
  states: ReadonlyMap<string, AgentDmState>,
) {
  const rank = (agent: People["agents"][number]) => {
    const state = states.get(agent.agent_id);
    if (!state || state.availability === "unavailable") return 3;
    if (agent.presence === "online" || agent.presence === "busy") return 0;
    return 1;
  };
  return [...agents].sort((left, right) => {
    const diff = rank(left) - rank(right);
    if (diff !== 0) return diff;
    return left.name.localeCompare(right.name);
  });
}
