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
  agent: Pick<Schema<"AgentRegistration">, "credential_active"> & {
    dm_eligible?: boolean | null | undefined;
  },
  { readOnly, unverified }: { readOnly: boolean; unverified?: boolean },
) {
  if (readOnly) return "runtime.messageReadOnly";
  if (!agent.credential_active) return "runtime.noActiveCredential";
  if (unverified) return "runtime.messageUnverified";
  if (agent.dm_eligible !== true) return "runtime.messageDmUnavailable";
  return undefined;
}
