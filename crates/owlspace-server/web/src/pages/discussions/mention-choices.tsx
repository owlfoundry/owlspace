import type { People } from "../../api/boards";
import { AgentBadge, Avatar } from "../../components/ui";
import type { MentionChoice } from "../../components/ui/ComposerMentions";
import { agentRuntimeIcon } from "../fleet/Runtime";

export function humanMentionChoice(
  person: People["roster"][number],
): MentionChoice {
  return {
    kind: "human",
    id: person.account_id,
    label: person.display_name,
    icon: <Avatar name={person.display_name} src={person.avatar_url} />,
  };
}

export function agentMentionChoice(
  agent: People["agents"][number],
): MentionChoice {
  return {
    kind: "agent",
    id: agent.agent_id,
    label: agent.name,
    icon: (
      <AgentBadge
        name={agent.name}
        status={agent.presence}
        {...agentRuntimeIcon(agent.observed_runtime_state?.effective.harness)}
      />
    ),
  };
}
