import { useRef } from "react";
import type { People } from "../../api/boards";
import {
  channelApi,
  refreshDiscussions,
  type DiscussionPath,
} from "../../api/discussions";
import { ApiError, api, required, type Schema } from "../../api/session";
import { AgentLabel } from "../../components/AgentLabel";
import {
  isProjectFailure,
  ProjectFailure,
} from "../../components/ProjectFailure";
import { AgentBadge, Button, ErrorState, Pill } from "../../components/ui";
import { useAction } from "../../components/ui/action";
import { codeLabel } from "../../i18n/labels";
import { useLocale } from "../../i18n/provider";
import { agentRuntimeIcon } from "../fleet/Runtime";

export function AgentActivity({
  activity,
  path,
  project,
  people,
  canRetry,
  onError,
}: {
  activity: Schema<"ChannelAgentActivity">;
  path: DiscussionPath;
  project: string | null | undefined;
  people: People;
  canRetry: boolean;
  onError: (_error: unknown) => void;
}) {
  const { t } = useLocale();
  const action = useAction();
  const request = useRef<string | undefined>(undefined);
  const agent = people.agents.find(
    (entry) => entry.agent_id === activity.agent_id,
  );
  const name = agent?.name ?? t("discussions.agent");
  const reason = activity.reason;
  const skipped = reason?.startsWith("business_skip_");
  const failed = activity.status === "failed";
  const status = activity.intervention_reason
    ? codeLabel(t, activity.intervention_reason)
    : failed
      ? skipped
        ? codeLabel(t, "business_skip")
        : t("timeline.failed")
      : t(
          activity.phase === "queued"
            ? "timeline.queued"
            : activity.phase === "starting"
              ? "timeline.starting"
              : activity.phase === "running"
                ? "timeline.running"
                : "timeline.thinking",
        );

  async function retry() {
    const key = (request.current ??= crypto.randomUUID());
    try {
      required(
        await api.POST(`${channelApi}/deliveries/{delivery}/retry`, {
          params: {
            path: { ...path, delivery: activity.delivery_id },
            header: { "Idempotency-Key": key },
          },
        }),
      );
    } catch (error) {
      if (error instanceof ApiError && error.status < 500)
        request.current = undefined;
      onError(error);
      throw error;
    }
    await refreshDiscussions(path);
  }

  return (
    <li className="discussion-message discussion-agent-activity">
      <div className="message-avatar">
        <AgentBadge
          name={name}
          status={agent?.presence ?? "unknown"}
          {...agentRuntimeIcon(
            agent?.observed_runtime_state?.effective.harness,
          )}
        />
      </div>
      <div className="row collab-wrap spread discussion-activity-header">
        <div className="row collab-wrap discussion-author">
          <strong>
            <bdi>{name}</bdi>
          </strong>
          <AgentLabel />
          <Pill tone={failed ? "neutral" : "accent"}>{status}</Pill>
        </div>
        {canRetry && activity.retryable && (
          <Button
            size="sm"
            variant="quiet"
            disabled={action.pending}
            onClick={() => void action.run(retry)}
          >
            {action.pending ? t("timeline.retrying") : t("timeline.retry")}
          </Button>
        )}
      </div>
      {failed && reason && !activity.intervention_reason && (
        <div className="message-content discussion-activity-reason">
          {isProjectFailure(reason) ? (
            <ProjectFailure
              scope={path}
              reason={reason}
              project={project}
              machine={agent?.machine_id}
            />
          ) : (
            codeLabel(t, reason)
          )}
        </div>
      )}
      <ErrorState error={action.error} />
    </li>
  );
}
