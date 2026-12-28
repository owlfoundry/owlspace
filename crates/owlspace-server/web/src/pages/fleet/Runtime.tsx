import {
  runtimeDraft,
  runtimeEdits,
  runtimeValues,
  changeRuntimeHarness,
  replaceRuntime,
  type RuntimeDraft,
} from "../../api/runtime-config-draft";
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
  Field,
  Select,
  Option,
  Input,
  Pill,
} from "../../components/ui";
import { useAction } from "../../components/ui/action";
import type { Scope as ProjectScope } from "../../api/workspace-cache";

const runtimes: Record<string, { label: string; icon?: string }> = {
  claude: { label: "Claude Code", icon: "claude-color.svg" },
  codex: { label: "Codex", icon: "codex-color.svg" },
  "a13n-harness-ui": {
    label: "a13n Harness UI",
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
export function AgentRuntime({
  path,
  agent,
  observedMachine,
  edit,
  editLane,
  floatingSaveBar = false,
  refresh,
}: {
  path: AgentPath;
  agent: Schema<"AgentRegistration">;
  observedMachine?:
    Schema<"ObservedMachineRuntimeCapabilities"> | null | undefined;
  edit: boolean;
  editLane: boolean;
  floatingSaveBar?: boolean;
  refresh: () => Promise<unknown>;
}) {
  const { t } = useLocale();
  const action = useAction();
  const [draft, setDraft] = useState<Partial<RuntimeDraft>>({});
  const heading = useId();
  const config = agent.desired_runtime_config;
  const observed = agent.observed_runtime_state;
  const effective = observed?.effective;
  const saved = runtimeDraft(config);
  const values = runtimeValues(saved, draft, editLane);
  const detected = observedMachine?.harnesses ?? [];
  const channels = (harness: string) =>
    detected.find(
      (runtime) => runtime.harness === (harness || effective?.harness),
    )?.available_channels ?? [];
  // The PUT replaces the entire object. Apply only edited fields to the latest
  // saved projection, including an explicit clear when switching runtimes.
  if (
    editLane &&
    draft.harness !== undefined &&
    values.harness !== saved.harness
  )
    values.channel = changeRuntimeHarness(
      values,
      values.harness,
      channels(values.harness),
    ).channel;
  const dirty = Object.keys(runtimeEdits(saved, values)).length > 0;
  useNavigationDraft(edit && dirty, "machine");
  useNavigationLock(action.pending);
  const harnesses = [
    ...new Set(
      [
        ...detected.map(({ harness }) => harness),
        saved.harness,
        values.harness,
      ].filter(Boolean),
    ),
  ];
  const difference =
    effective &&
    (Object.keys(saved) as (keyof RuntimeDraft)[]).some(
      (key) => saved[key] && saved[key] !== String(effective[key] ?? ""),
    );
  const set = (key: keyof RuntimeDraft, value: string) =>
    setDraft(runtimeEdits(saved, { ...values, [key]: value }));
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
      setDraft({});
    });
  const channelChoices = [
    ...new Set([...channels(values.harness), values.channel].filter(Boolean)),
  ];
  const badge = effective?.harness ? agentRuntimeIcon(effective.harness) : {};
  return (
    <section className="runtime-comparison" aria-labelledby={heading}>
      <h2 id={heading}>{t("runtime.settingsTitle")}</h2>
      <div className="runtime-effective">
        {effective?.harness ? (
          <>
            <AgentBadge
              name={runtimeName(effective.harness)}
              status={agent.presence}
              {...badge}
            />
            <div>
              <strong>{runtimeName(effective.harness)}</strong>
              <div className="meta">
                {[effective.model, effective.channel]
                  .filter(Boolean)
                  .join(" · ") || t("runtime.effectiveRuntime")}
              </div>
            </div>
          </>
        ) : (
          <span>{t("runtime.unavailableNoRuntimeStateHasBeenReported")}</span>
        )}
        {difference && observed && (
          <Pill tone="warning">
            {t(
              observed.config_source === "local_override"
                ? sourceName.local_override
                : "runtime.savedConfigPending",
            )}
          </Pill>
        )}
      </div>
      {!effective?.harness && (
        <RuntimeLocalGuidance
          mode={agent.presence === "offline" ? "offline" : "discover"}
        />
      )}
      {edit && (
        <form
          className="runtime-config-form"
          onSubmit={(event) => {
            event.preventDefault();
            if (dirty && !action.pending) void save(replaceRuntime(values));
          }}
        >
          <Field label={t("runtime.detectedRuntimes")}>
            <Select
              value={values.harness}
              disabled={!editLane || action.pending}
              onValueChange={(harness) =>
                setDraft(
                  runtimeEdits(
                    saved,
                    changeRuntimeHarness(values, harness, channels(harness)),
                  ),
                )
              }
            >
              <Option value="">{t("runtime.automatic")}</Option>
              {harnesses.map((harness) => (
                <Option
                  value={harness}
                  key={harness}
                  icon={
                    <AgentBadge
                      name={runtimeName(harness)}
                      status="unknown"
                      {...agentRuntimeIcon(harness)}
                    />
                  }
                >
                  {runtimeName(harness)}
                </Option>
              ))}
            </Select>
          </Field>
          <Field label={t("runtime.optionalModel")}>
            <Input
              value={values.model}
              maxLength={128}
              disabled={action.pending}
              placeholder={t("runtime.automatic")}
              onChange={(event) => set("model", event.currentTarget.value)}
            />
          </Field>
          <details className="runtime-advanced">
            <summary>{t("runtime.advancedSettings")}</summary>
            <div className="stack">
              <Field label={t("runtime.fieldChannel")}>
                <Select
                  value={values.channel}
                  disabled={!editLane || action.pending}
                  onValueChange={(channel) => set("channel", channel)}
                >
                  <Option value="">{t("runtime.automatic")}</Option>
                  {channelChoices.map((channel) => (
                    <Option key={channel} value={channel}>
                      {channel}
                    </Option>
                  ))}
                </Select>
              </Field>
              <Field label={t("runtime.fieldEffort")}>
                <Input
                  value={values.reasoning_effort}
                  maxLength={32}
                  placeholder={t("runtime.automatic")}
                  disabled={action.pending}
                  onChange={(event) =>
                    set("reasoning_effort", event.currentTarget.value)
                  }
                />
              </Field>
              <Field label={t("runtime.concurrentTurns")}>
                <Input
                  type="number"
                  min={1}
                  max={256}
                  value={values.max_concurrent_turns}
                  placeholder={t("runtime.automatic")}
                  disabled={action.pending}
                  onChange={(event) =>
                    set("max_concurrent_turns", event.currentTarget.value)
                  }
                />
              </Field>
              {editLane && config && !dirty && (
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
          </details>
          <ErrorState error={action.error} />
          {(!floatingSaveBar || dirty || action.pending) && (
            <div className={floatingSaveBar ? "drawer-save-bar" : "row"}>
              {dirty && (
                <Button
                  variant="quiet"
                  size="sm"
                  disabled={action.pending}
                  onClick={() => setDraft({})}
                >
                  {t("agents.discardChanges")}
                </Button>
              )}
              <Button
                type="submit"
                variant="primary"
                size="sm"
                disabled={!dirty || action.pending}
              >
                {action.pending ? t("auth.saving") : t("common.save")}
              </Button>
            </div>
          )}
        </form>
      )}
    </section>
  );
}
