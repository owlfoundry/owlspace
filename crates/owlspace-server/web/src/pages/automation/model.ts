import { useRef } from "react";
import { ApiError, type Schema } from "../../api/session";
import { workspaceApi } from "../../api/workspace";

export const schedules = `${workspaceApi}/schedules` as const;

export const triggers = `${workspaceApi}/event-triggers` as const;

export const scheduleApi = `${schedules}/{schedule}` as const;

export const triggerApi = `${triggers}/{trigger}` as const;

export const events = [
  "card.created",
  "card.moved",
  "card.commented",
  "card.comment_updated",
  "card.comment_deleted",
  "card.ready_unassigned",
  "card.prerequisite_reopened",
] as const;

export type Kind = "schedule" | "event_trigger";

export type Config = Schema<"Schedule"> | Schema<"EventTrigger">;

export type Agent = Schema<"AgentRegistration">;
export const canTargetAutomation = (agent?: Agent) =>
  !!agent?.dispatch_eligible &&
  agent.credential_active &&
  agent.delivery_purposes.includes("automation");

export type Change = "pause" | "resume" | "delete";

export const agentLabel = (agents: Agent[], id: string) =>
  agents.find((agent) => agent.agent_id === id)?.name ?? id;

export function useRequestKey() {
  const submission = useRef<{ signature: string; key: string } | undefined>(
    undefined,
  );
  return async (
    signature: string,
    write: (_header: { "Idempotency-Key": string }) => Promise<void>,
  ) => {
    const key =
      submission.current?.signature === signature
        ? submission.current.key
        : crypto.randomUUID();
    submission.current = { signature, key };
    try {
      await write({ "Idempotency-Key": key });
      submission.current = undefined;
    } catch (error) {
      if (error instanceof ApiError && error.status < 500)
        submission.current = undefined;
      throw error;
    }
  };
}
