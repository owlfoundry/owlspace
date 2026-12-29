import { useId, useLayoutEffect, useRef, useState } from "react";
import { Link, useLocation, useNavigate } from "react-router";
import {
  openDm,
  refreshDiscussions,
  setDmVisibility,
} from "../../api/discussions";
import { sessionProof, type Schema } from "../../api/session";
import { accessLost, readable, type Scope } from "../../api/workspace";
import { Button, ErrorState } from "../../components/ui";
import { useLocale } from "../../i18n/provider";
import { useWorkspaceProjection } from "../../shell/WorkspaceProjection";
import { agentDmUnavailable, existingAgentDm } from "./agent-dm";

export function AgentMessage({
  scope,
  account,
  agent,
  destination,
  readOnly,
  isViewer = false,
  unverified = false,
  nextStep = false,
  offlineQueueLabel = false,
  hideWhenUnavailable = false,
  buttonVariant = "quiet",
  credentialHintId,
  refresh,
}: {
  scope: Scope;
  account: string;
  agent: Schema<"AgentRegistration">;
  destination: string;
  readOnly: boolean;
  isViewer?: boolean;
  unverified?: boolean;
  nextStep?: boolean;
  offlineQueueLabel?: boolean;
  hideWhenUnavailable?: boolean;
  buttonVariant?: "quiet" | "secondary" | "primary";
  credentialHintId?: string;
  refresh: () => Promise<unknown>;
}) {
  const { t } = useLocale();
  const { channels } = useWorkspaceProjection();
  const navigate = useNavigate();
  const { key } = useLocation();
  const [opening, setOpening] = useState(false);
  const [openError, setOpenError] = useState<unknown>(null);
  const hint = useId();
  const epoch = useRef<symbol | null>(null);
  useLayoutEffect(() => {
    epoch.current = Symbol();
    setOpening(false);
    setOpenError(null);
    return () => {
      epoch.current = null;
    };
  }, [key, scope.org, scope.workspace, destination, account, agent.agent_id]);

  if (isViewer) {
    if (hideWhenUnavailable) return null;
    return (
      <div className="agent-message">
        <small className="muted" id={hint}>
          {t("discussions.agentDmViewerRestricted")}
        </small>
      </div>
    );
  }

  const summaries = readable(channels);
  const existing = existingAgentDm(summaries ?? [], account, agent.agent_id);
  const unavailable = agentDmUnavailable(agent, { readOnly, unverified });
  const queuesOffline =
    offlineQueueLabel &&
    agent.presence === "offline" &&
    agent.credential_active &&
    agent.response_eligible === true;
  const message = t(
    queuesOffline
      ? "runtime.messageQueuedOffline"
      : nextStep
        ? "runtime.messageAgent"
        : "runtime.message",
  );
  const viewOnly =
    existing &&
    (readOnly || Boolean(existing.archived_at) || existing.can_send !== true);
  const label = viewOnly ? t("runtime.viewConversation") : message;
  if (existing && !existing.dm_hidden) {
    const linkClass =
      buttonVariant === "secondary"
        ? "button button--secondary button--sm"
        : buttonVariant === "primary"
          ? "button button--primary button--sm"
          : "button button--quiet button--sm";
    return (
      <Link className={linkClass} to={`${destination}/${existing.id}`}>
        {label}
      </Link>
    );
  }

  if (unavailable && !existing) {
    const sharedHint =
      unavailable === "runtime.noActiveCredential"
        ? credentialHintId
        : undefined;
    if (hideWhenUnavailable || sharedHint) {
      if (!openError && (summaries || !channels.error)) return null;
      return (
        <div className="agent-message">
          <ErrorState error={openError} />
          {!summaries && (
            <ErrorState
              error={channels.error}
              again={() => void channels.refetch()}
            />
          )}
        </div>
      );
    }
    return (
      <div className="agent-message">
        <small className="muted" id={hint}>
          {t(unavailable)}
        </small>
        <ErrorState error={openError} />
        {!summaries && (
          <ErrorState
            error={channels.error}
            again={() => void channels.refetch()}
          />
        )}
      </div>
    );
  }

  const checking = !summaries ? "runtime.messageChecking" : undefined;
  const open = () => {
    if (checking || opening || !epoch.current) return;
    const attempt = epoch.current;
    setOpening(true);
    setOpenError(null);
    void (async () => {
      try {
        const proof = sessionProof(account, scope);
        const id =
          existing?.id ??
          (await openDm(scope, "agent", agent.agent_id, proof())).id;
        if (existing?.dm_hidden)
          await setDmVisibility({ ...scope, channel: id }, account, {
            hidden: false,
          });
        proof();
        if (epoch.current !== attempt) return;
        void refreshDiscussions(scope);
        void navigate(`${destination}/${id}`);
      } catch (error) {
        if (epoch.current !== attempt) return;
        setOpenError(error);
        if (accessLost(error)) {
          void refreshDiscussions(scope);
          void refresh();
        }
      } finally {
        if (epoch.current === attempt) setOpening(false);
      }
    })();
  };

  return (
    <div className="agent-message">
      <Button
        variant={buttonVariant}
        size="sm"
        disabled={!!checking || opening}
        aria-describedby={checking ? hint : undefined}
        onClick={open}
      >
        {opening ? t("runtime.openingConversation") : label}
      </Button>
      {checking && (
        <small className="muted" id={hint}>
          {t(checking)}
        </small>
      )}
      <ErrorState error={openError} {...(checking ? {} : { again: open })} />
      {!summaries && (
        <ErrorState
          error={channels.error}
          again={() => void channels.refetch()}
        />
      )}
    </div>
  );
}
