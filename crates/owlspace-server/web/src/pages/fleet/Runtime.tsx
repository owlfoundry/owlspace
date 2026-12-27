import {
  daemonStatusCommand,
  discoverRuntimesCommand,
  qualifyRuntimeCommand,
} from "../../api/runtime-commands";
import {
  useNavigationDraft,
  useNavigationLock,
} from "../../components/ui/navigation-lock";
import { useLocale, type Key } from "../../i18n/provider";
import { useId, useState } from "react";
import { api, appUrl, ensureOk, type Schema } from "../../api/session";
import { Time } from "../../components/ui/Operations";
import {
  AgentBadge,
  Button,
  ErrorState,
  Input,
  Pill,
} from "../../components/ui";
import { field, useAction } from "../../components/ui/action";
import type { Scope as ProjectScope } from "../../api/workspace-cache";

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
const monoRuntimes = new Set([
  "cline",
  "cursor",
  "copilot",
  "githubcopilot",
  "opencode",
  "windsurf",
]);

function iconUrl(harness: string | null | undefined) {
  const icon =
    harness && Object.hasOwn(runtimes, harness)
      ? runtimes[harness]?.icon
      : undefined;
  return icon ? appUrl(`runtimes/${icon}`) : undefined;
}

export function agentRuntimeIcon(harness: string | null | undefined): {
  image?: string;
  mono: boolean;
} {
  const image = iconUrl(harness);
  const mono = !!harness && monoRuntimes.has(harness);
  return image ? { image, mono } : { mono: false };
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
  secondary,
  nameControl,
}: {
  agent: Schema<"AgentRegistration">;
  secondary?: import("react").ReactNode;
  nameControl?: import("react").ReactNode;
}) {
  const { t } = useLocale();
  // A desired harness is not an observation of the running process.
  const harness = agent.observed_runtime_state?.effective.harness;
  const icon = iconUrl(harness);
  const mono =
    !!harness &&
    [
      "cline",
      "cursor",
      "copilot",
      "githubcopilot",
      "opencode",
      "windsurf",
    ].includes(harness);
  return (
    <div className="row agent-identity">
      <AgentBadge
        name={agent.name}
        status={agent.presence}
        mono={mono}
        {...(icon ? { image: icon } : {})}
      />
      <div>
        {nameControl ?? <strong>{agent.name}</strong>}
        <div className="row agent-status">
          {secondary}
          {harness ? (
            <bdi>{runtimeName(harness)}</bdi>
          ) : (
            agent.desired_runtime_config?.harness && (
              <bdi>
                {t("runtime.desiredHarness", {
                  harness: runtimeName(agent.desired_runtime_config.harness),
                })}
              </bdi>
            )
          )}
        </div>
      </div>
    </div>
  );
}

export function RuntimeLocalGuidance({
  mode,
  harness,
  channel,
  defaultOpen = false,
}: {
  mode: "discover" | "qualify" | "offline";
  harness?: string | undefined;
  channel?: string | undefined;
  defaultOpen?: boolean;
}) {
  const { t } = useLocale();
  if (mode === "offline") {
    return (
      <details className="runtime-guidance" open={defaultOpen}>
        <summary>{t("runtime.discoverGuidanceStep2")}</summary>
        <ol className="runtime-guidance-steps">
          <li>
            <code dir="ltr">{daemonStatusCommand()}</code>
          </li>
          <li>
            <code dir="ltr">owlspace daemon start</code>
          </li>
        </ol>
      </details>
    );
  }
  const checkCommand =
    mode === "qualify"
      ? qualifyRuntimeCommand(harness, { channel })
      : undefined;
  const exerciseCommand =
    mode === "qualify"
      ? qualifyRuntimeCommand(harness, { channel, exerciseTurn: true })
      : undefined;
  if (mode === "discover" || !checkCommand || !exerciseCommand) {
    return (
      <details className="runtime-guidance" open={defaultOpen}>
        <summary>{t("runtime.discoverGuidanceTitle")}</summary>
        <ol className="runtime-guidance-steps">
          <li>
            <span>{t("runtime.discoverGuidanceStep1")}</span>
            <code dir="ltr">{discoverRuntimesCommand()}</code>
          </li>
          <li>
            <span>{t("runtime.discoverGuidanceStep2")}</span>
            <code dir="ltr">{daemonStatusCommand()}</code>
          </li>
          {mode === "qualify" && (
            <li>
              <span>{t("runtime.qualifyGuidanceUnknownHarness")}</span>
            </li>
          )}
        </ol>
      </details>
    );
  }
  return (
    <details className="runtime-guidance" open={defaultOpen}>
      <summary>{t("runtime.qualifyGuidanceTitle")}</summary>
      <ol className="runtime-guidance-steps">
        <li>
          <span>{t("runtime.qualifyGuidanceCheck")}</span>
          <code dir="ltr">{checkCommand}</code>
        </li>
        <li>
          <span>{t("runtime.qualifyGuidanceExercise")}</span>
          <code dir="ltr">{exerciseCommand}</code>
        </li>
      </ol>
    </details>
  );
}

export function ObservedHarnesses({
  observed,
  embedded = false,
  showGuidance = true,
}: {
  embedded?: boolean;
  observed?: Schema<"ObservedMachineRuntimeCapabilities"> | null | undefined;
  showGuidance?: boolean;
}) {
  const { t } = useLocale();
  const unverified = observed?.harnesses.find(
    (runtime) => runtime.available_channels.length === 0,
  );
  return (
    <div className={embedded ? "runtime-inventory" : "machine-observation"}>
      <div className="row spread operation-wrap">
        {!embedded && <h3>{t("runtime.detectedRuntimes")}</h3>}
        {observed && (
          <p className="muted">
            {t("runtime.reported")} <Time value={observed.reported_at} />
          </p>
        )}
      </div>
      {observed?.harnesses.length ? (
        <>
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
                      <Pill key={channel} tone="success">
                        {channel}
                      </Pill>
                    ))
                  ) : (
                    <Pill tone="warning">
                      {t("runtime.noVerifiedChannels")}
                    </Pill>
                  )}
                </li>
              );
            })}
          </ul>
          {showGuidance && unverified && (
            <RuntimeLocalGuidance mode="qualify" harness={unverified.harness} />
          )}
        </>
      ) : (
        <>
          <p className="muted">
            {observed
              ? t("runtime.noRuntimesDetectedInTheLastReport")
              : t("runtime.thisMachineHasnTReportedRuntimeCapabilities")}
          </p>
          {showGuidance && observed && <RuntimeLocalGuidance mode="discover" />}
        </>
      )}
    </div>
  );
}

const sourceName = {
  local_override: "runtime.sourceLocal",
  remote_desired: "runtime.sourceRemote",
  auto_detected: "runtime.sourceAuto",
} satisfies Record<Schema<"RuntimeConfigSource">, Key>;
const runtimeFields = [
  { key: "harness", label: "runtime.fieldHarness", max: 64 },
  { key: "channel", label: "runtime.fieldChannel", max: 64 },
  { key: "model", label: "runtime.fieldModel", max: 128 },
  { key: "reasoning_effort", label: "runtime.fieldEffort", max: 32 },
  { key: "max_concurrent_turns", label: "runtime.concurrentTurns", max: 256 },
] as const;

export function AgentRuntime({
  path,
  agent,
  observedMachine,
  edit,
  floatingSaveBar = false,
  refresh,
}: {
  path: AgentPath;
  agent: Schema<"AgentRegistration">;
  observedMachine?:
    Schema<"ObservedMachineRuntimeCapabilities"> | null | undefined;
  edit: boolean;
  floatingSaveBar?: boolean;
  refresh: () => Promise<unknown>;
}) {
  const { t } = useLocale();
  const action = useAction();
  const [dirty, setDirty] = useState(false);
  const [formEpoch, setFormEpoch] = useState(0);
  useNavigationDraft(edit && dirty, "machine");
  useNavigationLock(action.pending);
  const heading = useId();
  const lists = {
    harness: `${heading}-runtimes`,
    channel: `${heading}-methods`,
  };
  const config = agent.desired_runtime_config;
  const observed = agent.observed_runtime_state;
  const [harness, setHarness] = useState(config?.harness ?? "");
  const verifiedChannels =
    observedMachine?.harnesses.find(
      (detected) =>
        detected.harness === (harness.trim() || observed?.effective.harness),
    )?.available_channels ?? [];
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
      setDirty(false);
      await refresh();
    });
  const discard = () => {
    setHarness(config?.harness ?? "");
    setDirty(false);
    setFormEpoch((value) => value + 1);
  };
  return (
    <section className="runtime-comparison" aria-labelledby={heading}>
      <div className="row spread operation-wrap">
        <h2 id={heading}>{t("runtime.settingsTitle")}</h2>
        {edit && config && !dirty && (
          <Button
            variant="quiet"
            size="sm"
            disabled={action.pending}
            onClick={() => void save({})}
          >
            {t("runtime.clearRuntimeConfiguration")}
          </Button>
        )}
      </div>
      <p className="muted">{t("runtime.selectionHint")}</p>
      <form
        key={formEpoch}
        className="runtime-config-form"
        onChange={(event) => {
          const data = new FormData(event.currentTarget);
          setHarness(field(data, "harness"));
          setDirty(
            runtimeFields.some(
              ({ key }) =>
                field(data, key).trim() !== String(config?.[key] ?? ""),
            ),
          );
        }}
        onSubmit={(event) => {
          event.preventDefault();
          if (!edit || !dirty || action.pending) return;
          const data = new FormData(event.currentTarget);
          const turns = field(data, "max_concurrent_turns");
          void save({
            harness: field(data, "harness").trim() || null,
            channel: field(data, "channel").trim() || null,
            model: field(data, "model").trim() || null,
            reasoning_effort: field(data, "reasoning_effort").trim() || null,
            max_concurrent_turns: turns ? Number(turns) : null,
          });
        }}
      >
        <div className="runtime-field-list">
          {runtimeFields.map(({ key, label, max }) => (
            <div className="runtime-field-item" key={key}>
              <div className="row spread runtime-field-head">
                <label
                  className="runtime-field-label"
                  id={`${heading}-${key}`}
                  htmlFor={`${heading}-input-${key}`}
                >
                  {t(label)}
                </label>
                <small className="muted">
                  {t("runtime.observedRuntime")}:{" "}
                  <code>{observed?.effective[key] ?? "—"}</code>
                </small>
              </div>
              {edit ? (
                <Input
                  id={`${heading}-input-${key}`}
                  aria-labelledby={`${heading}-${key}`}
                  name={key}
                  disabled={action.pending}
                  placeholder={t("runtime.automatic")}
                  {...(key === "max_concurrent_turns"
                    ? { type: "number", min: 1, max }
                    : { maxLength: max })}
                  defaultValue={config?.[key] ?? ""}
                  list={
                    key === "harness" || key === "channel"
                      ? lists[key]
                      : undefined
                  }
                />
              ) : (
                <code className="runtime-readonly-value">
                  {config?.[key] ?? t("runtime.automatic")}
                </code>
              )}
            </div>
          ))}
        </div>
        {edit && (
          <>
            <datalist id={lists.harness}>
              {observedMachine?.harnesses.map((runtime) => (
                <option key={runtime.harness} value={runtime.harness}>
                  {runtimeName(runtime.harness)}
                </option>
              ))}
            </datalist>
            <datalist id={lists.channel}>
              {verifiedChannels.map((channel) => (
                <option key={channel} value={channel} />
              ))}
            </datalist>
          </>
        )}
        <ErrorState error={action.error} />
        <div className="row spread operation-wrap runtime-summary">
          <div className="row operation-wrap muted">
            {observed ? (
              <>
                <Pill>
                  {observed.effective.harness
                    ? t(sourceName[observed.config_source])
                    : t("runtime.noneSelected")}
                </Pill>
                <span>
                  {t("runtime.reported")} <Time value={observed.reported_at} />
                </span>
              </>
            ) : (
              t("runtime.unavailableNoRuntimeStateHasBeenReported")
            )}
          </div>
          {edit && !floatingSaveBar && (
            <div className="row operation-wrap">
              <Button type="submit" disabled={!dirty || action.pending}>
                {action.pending
                  ? t("auth.saving")
                  : t("runtime.saveRuntimeConfiguration")}
              </Button>
            </div>
          )}
        </div>
        {edit && floatingSaveBar && (dirty || action.pending) && (
          <div className="drawer-save-bar" role="region">
            <span className="muted">{t("agents.unsavedChanges")}</span>
            <div className="row">
              <Button
                variant="quiet"
                size="sm"
                disabled={action.pending}
                onClick={discard}
              >
                {t("agents.discardChanges")}
              </Button>
              <Button
                type="submit"
                variant="primary"
                size="sm"
                disabled={!dirty || action.pending}
              >
                {action.pending
                  ? t("auth.saving")
                  : t("runtime.saveRuntimeConfiguration")}
              </Button>
            </div>
          </div>
        )}
      </form>
    </section>
  );
}
