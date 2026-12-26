import { useId, useLayoutEffect, useRef } from "react";
import { Link, useLocation, useNavigate } from "react-router";
import { openDm, refreshDiscussions } from "../../api/discussions";
import { type Schema } from "../../api/session";
import { accessLost, readable, type Scope } from "../../api/workspace";
import { Button, ErrorState } from "../../components/ui";
import { useAction } from "../../components/ui/action";
import { useLocale } from "../../i18n/provider";
import { useWorkspaceProjection } from "../../shell/WorkspaceProjection";
import { agentDmUnavailable, existingAgentDm } from "./agent-dm";

export function AgentMessage({
  scope,
  account,
  agent,
  destination,
  readOnly,
  unverified = false,
  nextStep = false,
  offlineQueueLabel = false,
  buttonVariant = "quiet",
  credentialHintId,
  refresh,
}: {
  scope: Scope;
  account: string;
  agent: Schema<"AgentRegistration">;
  destination: string;
  readOnly: boolean;
  unverified?: boolean;
  nextStep?: boolean;
  offlineQueueLabel?: boolean;
  buttonVariant?: "quiet" | "secondary" | "primary";
  credentialHintId?: string;
  refresh: () => Promise<unknown>;
}) {
  const { t } = useLocale();
  const { channels } = useWorkspaceProjection();
  const navigate = useNavigate();
  const { key } = useLocation();
  const action = useAction();
  const hint = useId();
  const epoch = useRef<symbol | null>(null);
  useLayoutEffect(() => {
    epoch.current = Symbol();
    return () => {
      epoch.current = null;
    };
  }, [key, destination, account, agent.agent_id]);

  const summaries = readable(channels);
  const existing = existingAgentDm(summaries ?? [], account, agent.agent_id);
  const unavailable = agentDmUnavailable(agent, { readOnly, unverified });
  const isOffline = agent.presence !== "online" && agent.presence !== "busy";
  const message = t(
    offlineQueueLabel && isOffline && !unavailable
      ? "runtime.messageQueuedOffline"
      : nextStep
        ? "runtime.messageAgent"
        : "runtime.message",
  );
  if (existing) {
    const viewOnly =
      Boolean(unavailable) ||
      Boolean(existing.archived_at) ||
      existing.can_send !== true;
    const linkClass =
      buttonVariant === "secondary"
        ? "button button--secondary button--sm"
        : buttonVariant === "primary"
          ? "button button--primary button--sm"
          : "button button--quiet button--sm";
    return (
      <Link className={linkClass} to={`${destination}/${existing.id}`}>
        {viewOnly ? t("runtime.viewConversation") : message}
      </Link>
    );
  }

  const reason =
    unavailable ?? (!summaries ? "runtime.messageChecking" : undefined);
  const sharedHint =
    reason === "runtime.noActiveCredential" ? credentialHintId : undefined;
  const open = () => {
    if (reason || !epoch.current) return;
    const attempt = epoch.current;
    void action.run(async () => {
      try {
        const result = await openDm(scope, "agent", agent.agent_id);
        if (epoch.current !== attempt) return;
        void refreshDiscussions(scope);
        void navigate(`${destination}/${result.id}`);
      } catch (error) {
        if (epoch.current !== attempt) return;
        if (accessLost(error)) {
          void refreshDiscussions(scope);
          void refresh();
        }
        throw error;
      }
    });
  };

  return (
    <div className="agent-message">
      <Button
        variant={buttonVariant}
        size="sm"
        disabled={!!reason || action.pending}
        aria-describedby={reason ? (sharedHint ?? hint) : undefined}
        onClick={open}
      >
        {action.pending ? t("runtime.openingConversation") : message}
      </Button>
      {reason && !sharedHint && (
        <small className="muted" id={hint}>
          {t(reason)}
        </small>
      )}
      <ErrorState error={action.error} {...(reason ? {} : { again: open })} />
      {!summaries && (
        <ErrorState
          error={channels.error}
          again={() => void channels.refetch()}
        />
      )}
    </div>
  );
}
