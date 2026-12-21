import type { SiteCopy } from "../i18n/schema";
import { AgentBadge, type AgentState } from "./ui/Primitives";

const agentMeta = {
  builder: { mark: "B", name: "Builder", swatch: "orange" },
  scout: { mark: "S", name: "Scout", swatch: "blue" },
  space: { mark: "S", name: "@Space", swatch: "brand" },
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
  const { mark, name, swatch } = agentMeta[agent];
  return (
    <AgentBadge
      mark={mark}
      name={name}
      state={state}
      swatch={swatch}
      statusLabel={demo.agent[state]}
    />
  );
}
