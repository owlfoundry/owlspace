import { useLocale } from "../i18n/provider";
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
  const { t } = useLocale();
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
  const maintainable =
    canDelete && !org.suspended && workspace.lifecycle !== "deleted";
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
      <WorkspaceHeading title={t("webhooks.outboundWebhooks")}>
        {writable && result && (
          <Button variant="primary" onClick={() => setCreate(true)}>
            {t("webhooks.createWebhook")}
          </Button>
        )}
      </WorkspaceHeading>
      {!canDelete ? (
        <EmptyState
          title={t("webhooks.adminAccessRequired")}
          detail={t(
            "webhooks.workspaceAndOrganizationAdministratorsManageWebhookSubscriptions",
          )}
        />
      ) : (
        <>
          {orgAdmin && workspaceAdmin && (
            <div className="collab-tabs">
              <SegmentedControl
                label={t("webhooks.webhookScope")}
                value={defaults ? "organization" : "workspace"}
                options={[
                  { value: "workspace", label: t("workspace") },
                  {
                    value: "organization",
                    label: t("webhooks.organizationDefaults"),
                  },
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
            <WorkspaceInheritance scope={scope} writable={maintainable} />
          )}
          <p className="muted">
            {defaults
              ? t("webhook.orgDetail", { name: org.name })
              : t("webhook.workspaceDetail", { name: workspace.name })}
          </p>
          <ErrorState error={hooks.error} />
          {hooks.isPending && (
            <Skeleton label={t("webhooks.loadingWebhookRegistrations")} />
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
                    writable={maintainable}
                    canDelete={canDelete}
                  />
                ))}
              </ul>
            ) : (
              <EmptyState
                variant="section"
                title={t("webhooks.noWebhooksRegistered")}
                detail={t("webhooks.chooseADestinationAndTheEventsIt")}
              />
            ))}
          {writable && create && result && (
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
