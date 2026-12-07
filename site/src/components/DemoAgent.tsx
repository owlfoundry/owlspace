import type { SiteCopy } from "../i18n/schema";
import { AgentBadge, type AgentState } from "./ui/Primitives";

export function DemoAgent({
  demo,
  agent,
  state,
}: {
  demo: SiteCopy["demo"];
  agent: "scribe" | "scout";
  state: AgentState;
}) {
  return (
    <AgentBadge
      mark={agent === "scribe" ? "S" : "R"}
      name={agent === "scribe" ? "Scribe" : "Scout"}
      state={state}
      statusLabel={demo.agent[state]}
    />
  );
}
