import { SegmentedControl } from "../components/ui";
import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { useSearchParams } from "react-router";
import { api, required } from "../api/session";
import { readable } from "../api/workspace";
import { Button, EmptyState, ErrorState, Skeleton } from "../components/ui";
import {
  isOrgAdmin,
  isReadOnly,
  WorkspaceHeading,
  type WorkspaceProps,
} from "./Workspace";
import { hookKey, orgApi, wsApi } from "./webhooks/model";
import { WorkspaceInheritance } from "./webhooks/WorkspaceInheritance";
import { Registration } from "./webhooks/Registration";
import { RegistrationForm } from "./webhooks/WebhookDialog";

export function Webhooks({ org, workspace }: WorkspaceProps) {
  const scope = { org: org.organization_id, workspace: workspace.workspace_id };
  const orgAdmin = isOrgAdmin(org);
  const workspaceAdmin = workspace.effective_role === "admin";
  const [search, setSearch] = useSearchParams();
  const [create, setCreate] = useState(false);
  const defaults =
    orgAdmin && (search.get("scope") === "organization" || !workspaceAdmin);
  const canDelete = defaults ? orgAdmin : workspaceAdmin;
  const writable =
    canDelete && (defaults ? !org.suspended : !isReadOnly(org, workspace));
  const hooks = useQuery({
    queryKey: hookKey(scope, defaults),
    enabled: canDelete,
    queryFn: async ({ signal }) =>
      required(
        defaults
          ? await api.GET(orgApi, {
              params: { path: { org: scope.org } },
              signal,
            })
          : await api.GET(wsApi, { params: { path: scope }, signal }),
      ),
  });
  const result = readable(hooks);
  return (
    <div className="collab-surface">
      <WorkspaceHeading
        title="Outbound webhooks"
        detail="Send selected Card events to a verified HTTPS receiver."
      >
        {writable && result && (
          <Button variant="primary" onClick={() => setCreate(true)}>
            Create webhook
          </Button>
        )}
      </WorkspaceHeading>
      {!canDelete ? (
        <EmptyState
          title="Admin access required"
          detail="Workspace and Organization administrators manage webhook subscriptions."
        />
      ) : (
        <>
          {orgAdmin && workspaceAdmin && (
            <div className="collab-tabs">
              <SegmentedControl
                label="Webhook scope"
                value={defaults ? "organization" : "workspace"}
                options={[
                  { value: "workspace", label: "Workspace" },
                  { value: "organization", label: "Organization defaults" },
                ]}
                onChange={(next) =>
                  setSearch(
                    next === "organization" ? { scope: "organization" } : {},
                  )
                }
              />
            </div>
          )}
          {!defaults && (
            <WorkspaceInheritance scope={scope} writable={writable} />
          )}
          <p className="muted">
            {defaults
              ? `Default subscriptions for ${org.name}. Workspaces can opt out of inheritance.`
              : `Additional subscriptions for ${workspace.name}.`}
          </p>
          <ErrorState error={hooks.error} />
          {hooks.isPending && (
            <Skeleton label="Loading webhook registrations" />
          )}
          {result &&
            (result.webhooks.length ? (
              <ul className="collab-list">
                {result.webhooks.map((entry) => (
                  <Registration
                    scope={scope}
                    defaults={defaults}
                    key={entry.id}
                    entry={entry}
                    catalog={result.event_types}
                    writable={writable}
                    canDelete={canDelete}
                  />
                ))}
              </ul>
            ) : (
              <EmptyState
                title="No webhooks registered"
                detail="Choose a destination and the events it should receive."
              />
            ))}
          {create && result && (
            <RegistrationForm
              scope={scope}
              defaults={defaults}
              catalog={result.event_types}
              close={() => setCreate(false)}
            />
          )}
        </>
      )}
    </div>
  );
}
