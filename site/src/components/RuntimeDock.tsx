import type { DemoCardKey, SiteCopy } from "../i18n/schema";
import {
  demoCards,
  scenarioAgent,
  scenarioRuntime,
  type Scenario,
} from "./workspace-demo";

const agents = {
  builder: {
    name: "Builder",
    runtime: "Claude Code",
    icon: "claude-color",
    machine: demoCards.onboarding.machine,
  },
  scout: {
    name: "Scout",
    runtime: "Codex",
    icon: "codex-color",
    machine: demoCards.feedback.machine,
  },
} as const;

// IDs and filenames are shared data, not translated strings. Isolate them in
// either writing direction without fixing their order within a sentence.
const identifiers = /({[a-z]+})/g;
const tokens = {
  "{onboarding}": demoCards.onboarding.id,
  "{polish}": demoCards.polish.id,
  "{feedback}": demoCards.feedback.id,
  "{release}": demoCards.release.id,
  "{notes}": demoCards.feedback.file,
} as const;

export function RuntimeDock({
  demo,
  state,
  onSelect,
  detailId,
}: {
  demo: SiteCopy["demo"];
  state: Scenario;
  detailId: string;
  onSelect: (_card: DemoCardKey) => void;
}) {
  const runtime = scenarioRuntime(state);
  const active =
    state.view === "board" ? scenarioAgent(state, state.selected) : undefined;
  return (
    <div
      className="runtime-dock"
      role="group"
      aria-label={demo.runtimeDock.label}
    >
      {(["builder", "scout"] as const).map((agent) => {
        const { name, runtime: engine, icon, machine } = agents[agent];
        const { activity, status, card } = runtime[agent];
        return (
          <button
            className="runtime-pod"
            key={agent}
            type="button"
            data-agent={agent}
            data-active={agent === active}
            aria-pressed={agent === active}
            aria-controls={detailId}
            onClick={() => onSelect(card)}
          >
            <span className="runtime-pod-header">
              <img
                src={`/runtimes/${icon}.svg`}
                width="19"
                height="19"
                alt=""
              />
              <strong>
                <bdi dir="ltr">{name}</bdi>
              </strong>
              <span className="runtime-pod-device">
                <bdi dir="ltr">{engine}</bdi>
                <span aria-hidden="true">·</span>
                <bdi className="ui-id" dir="ltr">
                  {machine}
                </bdi>
              </span>
              <span className="runtime-pod-status" data-status={status}>
                {status === "waiting" ? demo.gate.cue : demo.agent[status]}
              </span>
            </span>
            <span className="runtime-pod-log" key={activity}>
              {demo.runtimeDock.logs[activity].map((line) => (
                <span className="runtime-log-line" key={line}>
                  <span className="runtime-log-prompt" aria-hidden="true">
                    ›
                  </span>
                  {line.split(identifiers).map((part, index) => {
                    const token = tokens[part as keyof typeof tokens];
                    return token ? (
                      <bdi className="ui-id" dir="ltr" key={index}>
                        {token}
                      </bdi>
                    ) : (
                      part
                    );
                  })}
                </span>
              ))}
            </span>
          </button>
        );
      })}
    </div>
  );
}
