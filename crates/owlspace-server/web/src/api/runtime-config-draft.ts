import type { Schema } from "./session";

export function runtimeDraft(
  config: Schema<"SetAgentRuntimeConfig"> | null | undefined,
) {
  return {
    harness: config?.harness ?? "",
    channel: config?.channel ?? "",
    model: config?.model ?? "",
    reasoning_effort: config?.reasoning_effort ?? "",
    max_concurrent_turns: String(config?.max_concurrent_turns ?? ""),
  };
}

export type RuntimeDraft = ReturnType<typeof runtimeDraft>;

export function runtimeEdits(saved: RuntimeDraft, values: RuntimeDraft) {
  const fields = Object.keys(saved) as (keyof RuntimeDraft)[];
  const edits: Partial<RuntimeDraft> = {};
  for (const field of fields) {
    if (values[field] !== saved[field]) edits[field] = values[field];
  }
  return edits;
}

export function runtimeValues(
  saved: RuntimeDraft,
  edits: Partial<RuntimeDraft>,
  editLane: boolean,
) {
  return editLane
    ? { ...saved, ...edits }
    : { ...saved, ...edits, harness: saved.harness, channel: saved.channel };
}

export function replaceRuntime(
  draft: RuntimeDraft,
): Schema<"SetAgentRuntimeConfig"> {
  return {
    harness: draft.harness.trim() || null,
    channel: draft.channel.trim() || null,
    model: draft.model.trim() || null,
    reasoning_effort: draft.reasoning_effort.trim() || null,
    max_concurrent_turns: draft.max_concurrent_turns
      ? Number(draft.max_concurrent_turns)
      : null,
  };
}

export function changeRuntimeHarness(
  draft: RuntimeDraft,
  harness: string,
  channels: readonly string[],
): RuntimeDraft {
  return {
    ...draft,
    harness,
    channel: channels.includes(draft.channel) ? draft.channel : "",
  };
}
