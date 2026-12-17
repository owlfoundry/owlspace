import { useLocale } from "../i18n/provider";
import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { api, required } from "../api/session";
import { readable } from "../api/workspace";
import { Button, EmptyState, ErrorState, Skeleton } from "../components/ui";
import {
  isOrgAdmin,
  isReadOnly,
  WorkspaceHeading,
  type WorkspaceProps,
} from "./Workspace";
import { hookKey, orgApi, wsApi, type WebhookScope } from "./webhooks/model";
import { WorkspaceInheritance } from "./webhooks/WorkspaceInheritance";
import { Registration } from "./webhooks/Registration";
import { RegistrationForm } from "./webhooks/WebhookDialog";

export function Webhooks({
  org,
  workspace,
}: {
  org: WorkspaceProps["org"];
  workspace?: WorkspaceProps["workspace"];
}) {
  const { t } = useLocale();
  const scope: WebhookScope = workspace
    ? { org: org.organization_id, workspace: workspace.workspace_id }
    : { org: org.organization_id };
  const defaults = !("workspace" in scope);
  const canDelete = workspace
    ? workspace.effective_role === "admin"
    : isOrgAdmin(org);
  const [create, setCreate] = useState(false);
  const writable =
    canDelete && (workspace ? !isReadOnly(org, workspace) : !org.suspended);
  const maintainable =
    canDelete && !org.suspended && workspace?.lifecycle !== "deleted";
  const hooks = useQuery({
    queryKey: hookKey(scope),
    meta: { clearOnAccessLoss: true },
    enabled: canDelete,
    queryFn: async ({ signal }) =>
      required(
        "workspace" in scope
          ? await api.GET(wsApi, { params: { path: scope }, signal })
          : await api.GET(orgApi, { params: { path: scope }, signal }),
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
          {"workspace" in scope && (
            <WorkspaceInheritance scope={scope} writable={maintainable} />
          )}
          <p className="muted">
            {defaults || !workspace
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
              catalog={result.event_types}
              close={() => setCreate(false)}
            />
          )}
        </>
      )}
    </div>
  );
}
