import { useState } from "react";
import { api, required } from "../../api/session";
import { titleCase, type Scope } from "../../api/workspace";
import { refreshWorkspace } from "../../api/ws";
import { AgentBadge, Button, ErrorState, Pill } from "../../components/ui";
import { useAction } from "../../components/ui/action";
import { RevisionDelete } from "../../components/ui/RevisionDialogs";
import {
  type Kind,
  type Config,
  type Agent,
  useRequestKey,
  type Change,
  scheduleApi,
  triggerApi,
  time,
  agentLabel,
} from "./model";
import { EditAutomation } from "./ScheduleDialog";
import { History } from "./HistoryDialog";

export function Entry({
  scope,
  kind,
  entry,
  agents,
  writable,
}: {
  scope: Scope;
  kind: Kind;
  entry: Config;
  agents: Agent[];
  writable: boolean;
}) {
  const [dialog, setDialog] = useState<"edit" | "history" | "delete">();
  const action = useAction();
  const withKey = useRequestKey();
  const refresh = () => refreshWorkspace(scope, "automation");
  async function change(operation: Change, revision: number) {
    await withKey(`${operation}:${revision}`, async (header) => {
      const body = { expected_revision: revision };
      if (kind === "schedule") {
        const request = {
          params: { path: { ...scope, schedule: entry.id }, header },
          body,
        };
        required(
          operation === "delete"
            ? await api.DELETE(scheduleApi, request)
            : operation === "pause"
              ? await api.POST(`${scheduleApi}/pause`, request)
              : await api.POST(`${scheduleApi}/resume`, request),
        );
      } else {
        const request = {
          params: { path: { ...scope, trigger: entry.id }, header },
          body,
        };
        required(
          operation === "delete"
            ? await api.DELETE(triggerApi, request)
            : operation === "pause"
              ? await api.POST(`${triggerApi}/pause`, request)
              : await api.POST(`${triggerApi}/resume`, request),
        );
      }
    });
  }
  const detail =
    "timing" in entry
      ? entry.timing.kind === "cron"
        ? `Cron · ${entry.timing.cron_expr} · ${entry.timezone}`
        : entry.timing.kind === "once"
          ? `Once · ${time(entry.timing.once_at)}`
          : `Every ${entry.timing.interval_seconds} seconds`
      : entry.event_type;
  return (
    <li className="collab-item">
      <div className="row collab-wrap spread">
        <div className="collab-name">
          <strong>{entry.name}</strong>
          <span className="meta">{detail}</span>
        </div>
        <Pill>{titleCase(entry.state)}</Pill>
      </div>
      <ol className="automation-targets" aria-label="Target order">
        {entry.target_agent_ids.map((id) => {
          const name = agentLabel(agents, id);
          return (
            <li key={id}>
              <AgentBadge
                name={name}
                status={
                  agents.find((agent) => agent.agent_id === id)?.presence ??
                  "unknown"
                }
              />
              {name}
            </li>
          );
        })}
      </ol>
      <div className="row collab-wrap">
        <Button onClick={() => setDialog("history")}>History</Button>
        {writable && entry.state !== "deleted" && (
          <>
            <Button onClick={() => setDialog("edit")}>Edit</Button>
            {(entry.state === "active" || entry.state === "paused") && (
              <Button
                disabled={action.pending}
                onClick={() =>
                  void action.run(async () => {
                    await change(
                      entry.state === "active" ? "pause" : "resume",
                      entry.revision,
                    );
                    await refresh();
                  })
                }
              >
                {entry.state === "active" ? "Pause" : "Resume"}
              </Button>
            )}
            <Button variant="quiet-danger" onClick={() => setDialog("delete")}>
              Delete
            </Button>
          </>
        )}
      </div>
      <ErrorState error={action.error} />
      {dialog === "edit" && (
        <EditAutomation
          scope={scope}
          kind={kind}
          entry={entry}
          agents={agents}
          close={() => setDialog(undefined)}
        />
      )}
      {dialog === "history" && (
        <History
          scope={scope}
          kind={kind}
          entry={entry}
          agents={agents}
          close={() => setDialog(undefined)}
        />
      )}
      {dialog === "delete" && (
        <RevisionDelete
          revision={entry.revision}
          close={() => setDialog(undefined)}
          title="Delete automation"
          label="Delete automation"
          remove={(revision) => change("delete", revision)}
          refresh={refresh}
        >
          <p>
            Delete <strong>{entry.name}</strong> and stop future runs?
          </p>
        </RevisionDelete>
      )}
    </li>
  );
}
