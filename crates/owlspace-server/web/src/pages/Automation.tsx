import { useLocale } from "../i18n/provider";
import { SurfaceSkeleton } from "../components/ui/Loading";
import { SegmentedControl } from "../components/ui";
import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { Link, useLocation, useSearchParams } from "react-router";
import { usePeople } from "../api/boards";
import { api, required } from "../api/session";
import { readable, workspaceKey } from "../api/workspace";
import { Button, EmptyState, ErrorState, Icon } from "../components/ui";
import { workspacePath } from "../routes";
import { isReadOnly, WorkspaceHeading, type WorkspaceProps } from "./Workspace";
import {
  canTargetAutomation,
  type Config,
  schedules,
  triggers,
} from "./automation/model";
import { AutomationGuide } from "./SettingsGuides";
import { Entry } from "./automation/AutomationEntry";
import { EditAutomation } from "./automation/ScheduleDialog";

export function Automation({ org, workspace, tenancy }: WorkspaceProps) {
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
    queryKey: workspaceKey(scope, "automation", "list", { kind }),
    queryFn: async ({ signal }): Promise<Config[]> =>
      required<Config[]>(
        isSchedule
          ? await api.GET(schedules, { params: { path: scope }, signal })
          : await api.GET(triggers, { params: { path: scope }, signal }),
      ),
  });
  const items = readable(query) ?? [];
  const canCreate = writable && agentsReady && agents.some(canTargetAutomation);
  const createAction = canCreate && (
    <Button
      variant="primary"
      icon={<Icon name="plus" />}
      onClick={() => setCreate(true)}
    >
      {t(
        isSchedule
          ? "automation.createSchedule"
          : "automation.createEventTrigger",
      )}
    </Button>
  );
  return (
    <div className="collab-surface">
      <WorkspaceHeading title={t("automation.automation")}>
        {items.length > 0 && createAction}
      </WorkspaceHeading>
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
      <ErrorState error={query.error} again={() => void query.refetch()} />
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
        !query.error && (
          <EmptyState
            icon={isSchedule ? "clock" : "sliders"}
            illustration={
              canCreate && <AutomationGuide key={kind} schedule={isSchedule} />
            }
            title={t(
              isSchedule
                ? "automation.noSchedules"
                : "automation.noEventTriggers",
            )}
            {...(writable &&
              agentsReady && {
                detail: t(
                  canCreate
                    ? isSchedule
                      ? "automation.setATimeAndOrderedAgentTargets"
                      : "automation.chooseACardEventAndTheAgents"
                    : "automation.needsAgent",
                ),
              })}
          >
            {canCreate
              ? createAction
              : writable &&
                agentsReady && (
                  <Link
                    className="button button--secondary"
                    to={workspacePath(tenancy, org, workspace, "agents")}
                  >
                    {t("automation.viewAgents")}
                  </Link>
                )}
          </EmptyState>
        )
      )}
      {writable && create && (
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
