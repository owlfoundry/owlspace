import { useId, useState } from "react";
import { api, appUrl, ensureOk, type Schema } from "../../api/session";
import { Time } from "../../components/ui/Operations";
import {
  AgentBadge,
  Button,
  ErrorState,
  Field,
  Input,
  Pill,
} from "../../components/ui/Primitives";
import { field, useAction } from "../../components/ui/action";
import type { ProjectScope } from "../../components/ProjectPicker";

const runtimes: Record<string, { label: string; icon?: string }> = {
  claude: { label: "Claude Code", icon: "claude-color.svg" },
  codex: { label: "Codex", icon: "codex-color.svg" },
  "a13n-harness-ui": {
    label: "Agent Foundation",
    icon: "agent-foundation.svg",
  },
  antigravity: { label: "Antigravity", icon: "antigravity-color.svg" },
  opencode: { label: "OpenCode", icon: "opencode.svg" },
  gemini: { label: "Gemini", icon: "gemini-color.svg" },
  cursor: { label: "Cursor", icon: "cursor.svg" },
  openclaw: { label: "OpenClaw", icon: "openclaw-color.svg" },
  pi: { label: "Pi" },
  exec: { label: "Custom exec" },
  cline: { label: "Cline", icon: "cline.svg" },
  copilot: { label: "GitHub Copilot", icon: "githubcopilot.svg" },
  githubcopilot: { label: "GitHub Copilot", icon: "githubcopilot.svg" },
  "kimi-code": { label: "Kimi Code", icon: "kimi-color.svg" },
  kimi: { label: "Kimi", icon: "kimi-color.svg" },
  "qwen-code": { label: "Qwen Code", icon: "qwen-color.svg" },
  qwen: { label: "Qwen", icon: "qwen-color.svg" },
  qwenpaw: { label: "QwenPaw", icon: "qwen-color.svg" },
  codebuddy: { label: "CodeBuddy" },
  trae: { label: "Trae" },
  qoder: { label: "Qoder" },
  "minimax-code": { label: "MiniMax Code" },
  "deepseek-harness": { label: "DeepSeek Harness" },
  "grok-build": { label: "Grok Build" },
  kiro: { label: "Kiro" },
  windsurf: { label: "Windsurf", icon: "windsurf.svg" },
};
export type AgentPath = ProjectScope & { machine: string; agent: string };
export type BindingPath = Omit<AgentPath, "agent">;
export function runtimeName(harness: string) {
  return Object.hasOwn(runtimes, harness)
    ? (runtimes[harness]?.label ?? harness)
    : harness;
}
function iconUrl(harness: string | null | undefined) {
  const icon =
    harness && Object.hasOwn(runtimes, harness)
      ? runtimes[harness]?.icon
      : undefined;
  return icon ? appUrl(`runtimes/${icon}`) : undefined;
}

export function MachineMark() {
  return (
    <span className="machine-mark" aria-hidden="true">
      <svg
        width="20"
        height="20"
        viewBox="0 0 20 20"
        fill="none"
        stroke="currentColor"
        strokeWidth="1.45"
        strokeLinecap="round"
        strokeLinejoin="round"
      >
        <rect x="2.5" y="3.5" width="15" height="9" rx="2" />
        <path d="M6 16h8m-4-3.5V16m-4-8h.1m3 0h.1" />
      </svg>
    </span>
  );
}

export function AgentIdentity({
  agent,
}: {
  agent: Schema<"AgentRegistration">;
}) {
  // A desired harness is not an observation of the running process.
  const icon = iconUrl(agent.observed_runtime_state?.effective.harness);
  return (
    <div className="row agent-identity">
      <AgentBadge
        name={agent.name}
        status={agent.presence}
        {...(icon ? { image: icon } : {})}
      />
      <div>
        <strong>{agent.name}</strong>
        <div className="row agent-status">
          {agent.presence} <span aria-hidden="true">·</span>{" "}
          {agent.credential_active ? "Credential active" : "Credential revoked"}
        </div>
      </div>
    </div>
  );
}

export function ObservedHarnesses({
  observed,
}: {
  observed?: Schema<"ObservedMachineRuntimeCapabilities"> | null | undefined;
}) {
  return (
    <div className="machine-observation">
      <div className="row spread operation-wrap">
        <h3>Detected runtimes</h3>
        {observed && (
          <p className="muted">
            Reported <Time value={observed.reported_at} />
          </p>
        )}
      </div>
      {observed?.harnesses.length ? (
        <ul className="runtime-list">
          {observed.harnesses.map((runtime) => {
            const icon = iconUrl(runtime.harness);
            return (
              <li className="row operation-wrap" key={runtime.harness}>
                {icon && <img src={icon} width="18" height="18" alt="" />}
                <strong>{runtimeName(runtime.harness)}</strong>
                {runtime.version && <code>{runtime.version}</code>}
                {runtime.available_channels.length ? (
                  runtime.available_channels.map((channel) => (
                    <Pill key={channel}>{channel}</Pill>
                  ))
                ) : (
                  <span className="muted">No verified channels</span>
                )}
              </li>
            );
          })}
        </ul>
      ) : (
        <p className="muted">
          {observed
            ? "No runtimes detected in the last report."
            : "This Machine hasn’t reported runtime capabilities."}
        </p>
      )}
    </div>
  );
}

const sourceName: Record<Schema<"RuntimeConfigSource">, string> = {
  local_override: "Local override",
  remote_desired: "Remote desired configuration",
  auto_detected: "Auto-detected",
};
const runtimeFields = [
  { key: "harness", label: "Harness", max: 64 },
  { key: "channel", label: "Channel", max: 64 },
  { key: "model", label: "Model", max: 128 },
  { key: "reasoning_effort", label: "Reasoning effort", max: 32 },
] as const;

function RuntimeValues({
  config,
}: {
  config?: Schema<"AgentRuntimeConfig"> | null | undefined;
}) {
  return (
    <dl className="operation-facts">
      {runtimeFields.map(({ key, label }) => (
        <div key={key}>
          <dt>{label}</dt>
          <dd>
            <code>{config?.[key] ?? "—"}</code>
          </dd>
        </div>
      ))}
      <div>
        <dt>Concurrent turns</dt>
        <dd>{config?.max_concurrent_turns ?? "—"}</dd>
      </div>
    </dl>
  );
}

export function AgentRuntime({
  path,
  agent,
  observedMachine,
  edit,
  refresh,
}: {
  path: AgentPath;
  agent: Schema<"AgentRegistration">;
  observedMachine?:
    Schema<"ObservedMachineRuntimeCapabilities"> | null | undefined;
  edit: boolean;
  refresh: () => Promise<unknown>;
}) {
  const action = useAction();
  const harnessId = useId();
  const channelId = useId();
  const config = agent.desired_runtime_config;
  const observed = agent.observed_runtime_state;
  const [harness, setHarness] = useState(config?.harness ?? "");
  const verifiedChannels =
    observedMachine?.harnesses.find((detected) => detected.harness === harness)
      ?.available_channels ?? [];
  const save = (body: Schema<"SetAgentRuntimeConfig">) =>
    action.run(async () => {
      ensureOk(
        (
          await api.PUT(
            "/api/browser/organizations/{org}/workspaces/{workspace}/machines/{machine}/agents/{agent}/runtime-config",
            { params: { path }, body },
          )
        ).response,
      );
      await refresh();
    });
  return (
    <div className="runtime-comparison">
      <section className="operation-card stack">
        <div>
          <h3>Desired runtime</h3>
          <p className="muted">
            Empty fields defer to the Machine’s runtime selection.
          </p>
        </div>
        {edit ? (
          <form
            className="stack"
            onSubmit={(event) => {
              event.preventDefault();
              const data = new FormData(event.currentTarget);
              const turns = field(data, "max_concurrent_turns");
              void save({
                harness: field(data, "harness").trim() || null,
                channel: field(data, "channel").trim() || null,
                model: field(data, "model").trim() || null,
                reasoning_effort:
                  field(data, "reasoning_effort").trim() || null,
                max_concurrent_turns: turns ? Number(turns) : null,
              });
            }}
          >
            <div className="runtime-fields">
              <Field label="Harness">
                <Input
                  name="harness"
                  value={harness}
                  onChange={(event) => setHarness(event.target.value)}
                  list={harnessId}
                  maxLength={64}
                />
              </Field>
              <datalist id={harnessId}>
                {observedMachine?.harnesses.map((runtime) => (
                  <option key={runtime.harness} value={runtime.harness}>
                    {runtimeName(runtime.harness)}
                  </option>
                ))}
              </datalist>
              <Field label="Channel">
                <Input
                  name="channel"
                  defaultValue={config?.channel ?? ""}
                  list={channelId}
                  maxLength={64}
                />
              </Field>
              <datalist id={channelId}>
                {verifiedChannels.map((channel) => (
                  <option key={channel} value={channel} />
                ))}
              </datalist>
              {runtimeFields.slice(2).map(({ key, label, max }) => (
                <Field label={label} key={key}>
                  <Input
                    name={key}
                    defaultValue={config?.[key] ?? ""}
                    maxLength={max}
                  />
                </Field>
              ))}
              <Field label="Concurrent turns">
                <Input
                  name="max_concurrent_turns"
                  defaultValue={config?.max_concurrent_turns ?? ""}
                  type="number"
                  min={1}
                  max={256}
                />
              </Field>
            </div>
            <ErrorState error={action.error} />
            <div className="row operation-wrap">
              <Button type="submit" disabled={action.pending}>
                {action.pending ? "Saving…" : "Save desired runtime"}
              </Button>
              <Button
                variant="quiet"
                disabled={action.pending || !config}
                onClick={() => void save({})}
              >
                Clear desired runtime
              </Button>
            </div>
          </form>
        ) : (
          <RuntimeValues config={config} />
        )}
      </section>
      <section className="operation-card stack">
        <div>
          <h3>Observed runtime</h3>
          <p className="muted">Effective settings reported by the Machine.</p>
        </div>
        {observed ? (
          <>
            <Pill>{sourceName[observed.config_source]}</Pill>
            <RuntimeValues config={observed.effective} />
            <p className="muted">
              Reported <Time value={observed.reported_at} />
            </p>
          </>
        ) : (
          <p className="muted">
            Unavailable · No runtime state has been reported for this Agent.
          </p>
        )}
      </section>
    </div>
  );
}
