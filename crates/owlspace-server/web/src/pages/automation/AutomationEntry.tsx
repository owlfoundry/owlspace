import { codeLabel } from "../../i18n/labels";
import { useLocale } from "../../i18n/provider";
import { schedulePreview } from "./timing";
import { useState } from "react";
import { api, required } from "../../api/session";
import { type Scope } from "../../api/workspace";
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
  const { locale, t } = useLocale();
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
      ? schedulePreview(entry.timing, entry.timezone, locale)
      : codeLabel(t, entry.event_type);
  return (
    <li className="collab-item">
      <div className="row collab-wrap spread">
        <div className="collab-name">
          <strong>{entry.name}</strong>
          <span className="meta">{detail}</span>
        </div>
        <Pill>{codeLabel(t, entry.state)}</Pill>
      </div>
      <ol
        className="automation-targets"
        aria-label={t("automationEntry.targetOrder")}
      >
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
        <Button onClick={() => setDialog("history")}>
          {t("automationEntry.history")}
        </Button>
        {writable && entry.state !== "deleted" && (
          <>
            <Button onClick={() => setDialog("edit")}>
              {t("automationEntry.edit")}
            </Button>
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
                {entry.state === "active"
                  ? t("automationEntry.pause")
                  : t("limits.resume")}
              </Button>
            )}
            <Button variant="quiet-danger" onClick={() => setDialog("delete")}>
              {t("automationEntry.delete")}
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
          title={t("automationEntry.deleteAutomation")}
          label={t("automationEntry.deleteAutomation")}
          remove={(revision) => change("delete", revision)}
          refresh={refresh}
        >
          <p>{t("automation.deleteNamed", { name: entry.name })}</p>
        </RevisionDelete>
      )}
    </li>
  );
}
