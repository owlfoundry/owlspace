import { useLocale } from "../i18n/provider";
import { SurfaceSkeleton } from "../components/ui/Loading";
import { SegmentedControl } from "../components/ui";
import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { useLocation, useSearchParams } from "react-router";
import { usePeople } from "../api/boards";
import { api, required } from "../api/session";
import { readable, workspaceKey } from "../api/workspace";
import { Button, EmptyState, ErrorState } from "../components/ui";
import { isReadOnly, WorkspaceHeading, type WorkspaceProps } from "./Workspace";
import { type Config, schedules, triggers } from "./automation/model";
import { Entry } from "./automation/AutomationEntry";
import { EditAutomation } from "./automation/ScheduleDialog";

export function Automation({ org, workspace }: WorkspaceProps) {
  const { t } = useLocale();
  const scope = { org: org.organization_id, workspace: workspace.workspace_id };
  const writable =
    !isReadOnly(org, workspace) && workspace.effective_role !== "viewer";
  const where = useLocation();
  const [search, setSearch] = useSearchParams();
  const [create, setCreate] = useState(false);
  const kind =
    search.get("show") === "triggers" || search.get("tab") === "triggers"
      ? "event_trigger"
      : "schedule";
  const isSchedule = kind === "schedule";
  const { agents, agentsReady } = usePeople(scope);
  const query = useQuery({
    queryKey: workspaceKey(scope, "automation", kind),
    queryFn: async ({ signal }): Promise<Config[]> =>
      required<Config[]>(
        isSchedule
          ? await api.GET(schedules, { params: { path: scope }, signal })
          : await api.GET(triggers, { params: { path: scope }, signal }),
      ),
  });
  const items = readable(query) ?? [];
  return (
    <div className="collab-surface">
      <WorkspaceHeading title={t("automation.automation")}>
        {writable && (
          <Button variant="primary" onClick={() => setCreate(true)}>
            {isSchedule
              ? t("automation.createSchedule")
              : t("automation.createEventTrigger")}
          </Button>
        )}
      </WorkspaceHeading>
      <div className="list-tabs">
        <SegmentedControl
          label={t("automation.automationType")}
          value={kind}
          options={[
            { value: "schedule", label: t("automation.schedules") },
            { value: "event_trigger", label: t("automation.eventTriggers") },
          ]}
          onChange={(next) =>
            setSearch(next === "event_trigger" ? { show: "triggers" } : {}, {
              state: where.state,
            })
          }
        />
      </div>
      <ErrorState error={query.error} />
      {query.isPending ? (
        <SurfaceSkeleton kind="list" />
      ) : items.length ? (
        <ul className="collab-list collection-list">
          {items.map((entry) => (
            <Entry
              key={entry.id}
              scope={scope}
              kind={kind}
              entry={entry}
              agents={agents}
              agentsReady={agentsReady}
              writable={writable}
            />
          ))}
        </ul>
      ) : (
        <EmptyState
          variant="section"
          title={
            isSchedule
              ? t("automation.noSchedules")
              : t("automation.noEventTriggers")
          }
          detail={
            isSchedule
              ? t("automation.setATimeAndOrderedAgentTargets")
              : t("automation.chooseACardEventAndTheAgents")
          }
        />
      )}
      {create && (
        <EditAutomation
          scope={scope}
          kind={kind}
          agents={agents}
          agentsReady={agentsReady}
          close={() => setCreate(false)}
        />
      )}
    </div>
  );
}
