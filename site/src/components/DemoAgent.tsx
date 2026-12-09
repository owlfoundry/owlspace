import type { SiteCopy } from "../i18n/schema";
import { AgentBadge, type AgentState } from "./ui/Primitives";

const agentMeta = {
  scribe: { mark: "S", name: "Scribe" },
  scout: { mark: "R", name: "Scout" },
  space: { mark: "O", name: "@Space" },
} as const;

export function DemoAgent({
  demo,
  agent,
  state,
}: {
  demo: SiteCopy["demo"];
  agent: keyof typeof agentMeta;
  state: AgentState;
}) {
  const { mark, name } = agentMeta[agent];
  return (
    <AgentBadge
      mark={mark}
      name={name}
      state={state}
      statusLabel={demo.agent[state]}
    />
  );
}
