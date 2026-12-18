import type { Schema } from "../../api/session";

export function existingAgentDm(
  channels: readonly Schema<"ChannelSummary">[],
  account: string,
  agent: string,
) {
  return channels.find(
    (channel) =>
      channel.kind === "dm" &&
      channel.dm_user_account_id === account &&
      channel.dm_agent_id === agent,
  );
}

export function agentDmUnavailable(
  agent: Schema<"AgentRegistration">,
  { readOnly, unverified }: { readOnly: boolean; unverified?: boolean },
) {
  if (readOnly) return "runtime.messageReadOnly";
  if (!agent.credential_active) return "runtime.noActiveCredential";
  if (!agent.owner_can_write) return "runtime.messageOwnerReadOnly";
  if (unverified) return "runtime.messageUnverified";
  if (!agent.delivery_purposes.includes("attention"))
    return "runtime.messageNoAttention";
  return undefined;
}
