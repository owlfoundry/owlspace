import type { Schema } from "../../api/session";
import {
  deriveAgentOnboardingState,
  type AgentConnectionSnapshot,
} from "./onboarding-state.ts";

export type AutoHarness = Schema<"AutoConnectHarness">;

export const autoHarnesses = [
  "claude",
  "codex",
  "a13n-harness-ui",
  "antigravity",
  "opencode",
  "gemini",
  "cursor",
  "pi",
  "qwen-code",
  "kimi-code",
  "codebuddy",
  "qwenpaw",
  "trae",
  "qoder",
  "minimax-code",
  "deepseek-harness",
  "grok-build",
  "copilot",
  "kiro",
] as const satisfies readonly AutoHarness[];

export function isAutoHarness(value: string): value is AutoHarness {
  return autoHarnesses.some((harness) => harness === value);
}

export const agentPermissions = [
  { value: "read", label: "fleet.permissionRead" },
  { value: "write", label: "fleet.permissionWrite" },
  { value: "automation_write", label: "fleet.permissionAutomation" },
  { value: "dispatch", label: "fleet.permissionDispatch" },
] as const;

export function canAutoConnect(owned: boolean, harness: string) {
  return owned && isAutoHarness(harness);
}

export function inferWorkspace(ids: readonly string[], preferred?: string) {
  return preferred && ids.includes(preferred)
    ? preferred
    : ids.length === 1
      ? ids[0]
      : undefined;
}

export function autoConnectStage(
  harness: AutoHarness,
  agent: AgentConnectionSnapshot | undefined,
  expiresAt: string | undefined,
  failed: boolean,
  now: number,
  channel?: string,
) {
  // Read a new, picker-local binding after issuance. Core clears the report
  // when issuing a new claim; only the requested runtime's report can qualify.
  const state = deriveAgentOnboardingState({ codeIssued: true, agent });
  const matchingRuntime =
    state.observedHarness === harness &&
    (!channel || state.observedChannel === channel);
  if (agent?.credential_active) {
    if (agent.presence === "online" && state.canReply && matchingRuntime)
      return "ready";
    if (
      matchingRuntime &&
      (!state.dmEligible || state.replyEligibility !== "eligible")
    )
      return "limited";
    return "configuring";
  }
  if (failed || (expiresAt && Date.parse(expiresAt) <= now)) return "failed";
  return "waiting";
}

export async function connectSelection<T>(
  rows: readonly T[],
  ensureAttached: () => Promise<void>,
  connect: (_row: T) => Promise<void>,
) {
  await ensureAttached();
  await Promise.allSettled(rows.map(connect));
}
