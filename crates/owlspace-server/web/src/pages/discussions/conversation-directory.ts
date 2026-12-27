import type { People } from "../../api/boards";
import type { Schema } from "../../api/session";
import { agentDmUnavailable, existingAgentDm } from "../fleet/agent-dm";

export type HumanDmReasonKey =
  "runtime.messageReadOnly" | "discussions.dmRosterRequired";

export type AgentDmReasonKey =
  | NonNullable<ReturnType<typeof agentDmUnavailable>>
  | "discussions.agentDmViewerRestricted";

export type AgentDmStatusKey =
  | AgentDmReasonKey
  | "discussions.readOnlyHistory"
  | "discussions.agentCanReply"
  | "discussions.agentQueuedOffline"
  | "discussions.agentCanMessage"
  | "discussions.agentNoRuntime";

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
        readOnly || Boolean(existing.archived_at) || existing.can_send !== true,
    };
  }
  if (readOnly)
    return { kind: "unavailable", reasonKey: "runtime.messageReadOnly" };
  if (!callerRostered)
    return { kind: "unavailable", reasonKey: "discussions.dmRosterRequired" };
  return { kind: "start" };
}

export type AgentDmStatus =
  | "can_reply"
  | "queued_offline"
  | "can_message"
  | "no_runtime"
  | "read_only"
  | "unavailable";

export type AgentDmState =
  | {
      kind: "existing";
      channel: Schema<"ChannelSummary">;
      viewOnly: boolean;
      status: Exclude<AgentDmStatus, "unavailable">;
      statusKey: AgentDmStatusKey;
    }
  | {
      kind: "start";
      status: "can_reply" | "queued_offline" | "can_message" | "no_runtime";
      statusKey: AgentDmStatusKey;
    }
  | {
      kind: "unavailable";
      status: "unavailable";
      reasonKey: AgentDmReasonKey;
      statusKey: AgentDmReasonKey;
    };

function hasObservedRuntime(
  agent: Pick<Schema<"AgentRegistration">, "observed_runtime_state">,
) {
  return Boolean(agent.observed_runtime_state?.effective.harness?.trim());
}

function activeAgentStatus(
  agent: Pick<
    Schema<"AgentRegistration">,
    | "credential_active"
    | "presence"
    | "response_eligible"
    | "observed_runtime_state"
  >,
  machineKind?: Schema<"MachineKind"> | undefined,
): {
  status: "can_reply" | "queued_offline" | "can_message" | "no_runtime";
  statusKey: AgentDmStatusKey;
} {
  const canRespond =
    agent.credential_active && agent.response_eligible === true;
  if (agent.presence === "offline") {
    return canRespond
      ? {
          status: "queued_offline",
          statusKey: "discussions.agentQueuedOffline",
        }
      : { status: "can_message", statusKey: "discussions.agentCanMessage" };
  }
  if (agent.presence !== "online" && agent.presence !== "busy") {
    // Unknown presence must never promise offline queuing or live replies.
    return { status: "can_message", statusKey: "discussions.agentCanMessage" };
  }
  if (!canRespond) {
    return { status: "can_message", statusKey: "discussions.agentCanMessage" };
  }
  if (hasObservedRuntime(agent) || machineKind === "managed_service") {
    return { status: "can_reply", statusKey: "discussions.agentCanReply" };
  }
  return { status: "no_runtime", statusKey: "discussions.agentNoRuntime" };
}

/**
 * Resolve Agent DM actionability and honest secondary status.
 *
 * Server admission rules (`bindings.rs`, `channels/access.rs`, `channels/mod.rs`, `channels/posting.rs`):
 * - Viewers cannot read or open Agent DMs, even if a stale client cache holds an older summary.
 * - Non-viewer callers in suspended/archived scopes keep read access to existing Agent DMs (`viewOnly: true`).
 * - New Agent DM creation is gated by the server-computed `AgentRegistration.dm_eligible === true`
 *   (caller write, dispatch grant, active credential, target `read` grant, active organization); missing
 *   `dm_eligible` fails closed.
 * - `dispatch_eligible` is automation-only; attention-only or non-attention Agents can still have `dm_eligible=true`.
 * - `response_eligible` requires Agent `write` permission as well as dispatch/read/attention; `response_eligible=false`
 *   must not be treated as "the caller cannot open a DM", nor should `presence=online` promise replies when credentials
 *   are inactive or no local runtime has been observed.
 * - Existing Agent DMs returned by the server for non-viewers are readable; writability follows `readOnly`, `archived_at`,
 *   and server `can_send`, and is never shadowed by new-DM `dm_eligible`.
 */
export function agentDmState({
  agent,
  machineKind,
  account,
  channels,
  readOnly,
  isViewer,
}: {
  agent: Schema<"AgentRegistration">;
  machineKind?: Schema<"MachineKind"> | undefined;
  account: string;
  channels: readonly Schema<"ChannelSummary">[];
  readOnly: boolean;
  isViewer: boolean;
}): AgentDmState {
  if (isViewer) {
    return {
      kind: "unavailable",
      status: "unavailable",
      reasonKey: "discussions.agentDmViewerRestricted",
      statusKey: "discussions.agentDmViewerRestricted",
    };
  }

  const existing = existingAgentDm(channels, account, agent.agent_id);
  if (existing) {
    const viewOnly =
      readOnly || Boolean(existing.archived_at) || existing.can_send !== true;
    if (viewOnly) {
      return {
        kind: "existing",
        channel: existing,
        viewOnly: true,
        status: "read_only",
        statusKey: "discussions.readOnlyHistory",
      };
    }
    const active = activeAgentStatus(agent, machineKind);
    return {
      kind: "existing",
      channel: existing,
      viewOnly: false,
      status: active.status,
      statusKey: active.statusKey,
    };
  }

  const reasonKey = agentDmUnavailable(agent, { readOnly });
  if (reasonKey) {
    return {
      kind: "unavailable",
      status: "unavailable",
      reasonKey,
      statusKey: reasonKey,
    };
  }

  const active = activeAgentStatus(agent, machineKind);
  return {
    kind: "start",
    status: active.status,
    statusKey: active.statusKey,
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
    if (!state || state.status === "unavailable") return 4;
    if (state.status === "read_only") return 3;
    if (state.status === "can_reply") return 0;
    if (agent.presence === "online" || agent.presence === "busy") return 1;
    return 2;
  };
  return [...agents].sort((left, right) => {
    const diff = rank(left) - rank(right);
    if (diff !== 0) return diff;
    return left.name.localeCompare(right.name);
  });
}
