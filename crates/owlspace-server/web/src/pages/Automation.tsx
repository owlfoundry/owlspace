import { SegmentedControl } from "../components/ui";
import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { useSearchParams } from "react-router";
import { usePeople } from "../api/boards";
import { api, required } from "../api/session";
import { readable, workspaceKey } from "../api/workspace";
import { Button, EmptyState, ErrorState, Skeleton } from "../components/ui";
import { isReadOnly, WorkspaceHeading, type WorkspaceProps } from "./Workspace";
import { type Config, schedules, triggers } from "./automation/model";
import { Entry } from "./automation/AutomationEntry";
import { EditAutomation } from "./automation/ScheduleDialog";

export function Automation({ org, workspace }: WorkspaceProps) {
  const scope = { org: org.organization_id, workspace: workspace.workspace_id };
  const writable =
    !isReadOnly(org, workspace) && workspace.effective_role !== "viewer";
  const [search, setSearch] = useSearchParams();
  const [create, setCreate] = useState(false);
  const kind = search.get("show") === "triggers" ? "event_trigger" : "schedule";
  const isSchedule = kind === "schedule";
  const { agents } = usePeople(scope);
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
      <WorkspaceHeading
        title="Automation"
        detail="Schedule Agent work and respond to Workspace events."
      >
        {writable && (
          <Button variant="primary" onClick={() => setCreate(true)}>
            {isSchedule ? "Create schedule" : "Create event trigger"}
          </Button>
        )}
      </WorkspaceHeading>
      <div className="collab-tabs">
        <SegmentedControl
          label="Automation type"
          value={kind}
          options={[
            { value: "schedule", label: "Schedules" },
            { value: "event_trigger", label: "Event triggers" },
          ]}
          onChange={(next) =>
            setSearch(next === "event_trigger" ? { show: "triggers" } : {})
          }
        />
      </div>
      <ErrorState error={query.error} />
      {query.isPending ? (
        <Skeleton label="Loading automation" />
      ) : items.length ? (
        <ul className="collab-list">
          {items.map((entry) => (
            <Entry
              key={entry.id}
              scope={scope}
              kind={kind}
              entry={entry}
              agents={agents}
              writable={writable}
            />
          ))}
        </ul>
      ) : (
        <EmptyState
          title={isSchedule ? "No schedules" : "No event triggers"}
          detail={
            isSchedule
              ? "Set a time and ordered Agent targets to run work."
              : "Choose a Card event and the Agents that should respond."
          }
        />
      )}
      {create && (
        <EditAutomation
          scope={scope}
          kind={kind}
          agents={agents}
          close={() => setCreate(false)}
        />
      )}
    </div>
  );
}
