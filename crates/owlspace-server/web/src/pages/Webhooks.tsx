import { useLocale } from "../i18n/provider";
import { useQuery } from "@tanstack/react-query";
import { useEffect, useState } from "react";
import { api, required } from "../api/session";
import { readable } from "../api/workspace";
import {
  Button,
  EmptyState,
  ErrorState,
  Icon,
  Skeleton,
} from "../components/ui";
import {
  isOrgAdmin,
  isReadOnly,
  WorkspaceHeading,
  type WorkspaceProps,
} from "./Workspace";
import { hookKey, orgApi, wsApi, type WebhookScope } from "./webhooks/model";
import { WorkspaceInheritance } from "./webhooks/WorkspaceInheritance";
import { WebhookGuide } from "./SettingsGuides";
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
  const canDelete = workspace
    ? workspace.effective_role === "admin"
    : isOrgAdmin(org);
  const [create, setCreate] = useState(false);
  useEffect(() => {
    setCreate(false);
  }, [org.organization_id, workspace?.workspace_id]);
  const orgWorkspaces = workspace
    ? undefined
    : org.workspaces.filter((space) => space.lifecycle !== "deleted");
  const writable =
    canDelete && (workspace ? !isReadOnly(org, workspace) : !org.suspended);
  const maintainable =
    canDelete && !org.suspended && workspace?.lifecycle !== "deleted";
  const hooks = useQuery({
    queryKey: hookKey(scope, "list"),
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
  const createAction = writable && !hooks.error && (
    <Button
      variant="primary"
      icon={<Icon name="plus" />}
      onClick={() => setCreate(true)}
    >
      {t("webhooks.createWebhook")}
    </Button>
  );
  return (
    <div className="collab-surface">
      <WorkspaceHeading title={t("webhooks.outboundWebhooks")}>
        {!!result?.webhooks.length && createAction}
      </WorkspaceHeading>
      {!canDelete ? (
        <EmptyState
          icon="lock"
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
          {workspace?.lifecycle === "archived" && (
            <p className="callout" role="status">
              {t("webhooks.archivedWorkspaceDeliveryPaused")}
            </p>
          )}
          {!!result?.webhooks.length && (
            <p className="muted">
              {t(workspace ? "webhook.workspaceDetail" : "webhook.orgDetail")}
            </p>
          )}
          <ErrorState error={hooks.error} again={() => void hooks.refetch()} />
          {hooks.isPending && (
            <Skeleton label={t("webhooks.loadingWebhookRegistrations")} />
          )}
          {result &&
            (result.webhooks.length ? (
              <ul className="collab-list collection-list">
                {result.webhooks.map((entry) => (
                  <Registration
                    scope={scope}
                    key={entry.id}
                    entry={entry}
                    catalog={result.event_types}
                    workspaces={orgWorkspaces}
                    writable={maintainable}
                    canDelete={canDelete}
                  />
                ))}
              </ul>
            ) : (
              !hooks.error && (
                <EmptyState
                  icon="link"
                  illustration={writable && <WebhookGuide />}
                  title={t(
                    workspace
                      ? "webhooks.noWorkspaceWebhooks"
                      : "webhooks.noWebhooksRegistered",
                  )}
                  {...(writable && {
                    detail: t("webhooks.chooseADestinationAndTheEventsIt"),
                  })}
                >
                  {createAction}
                </EmptyState>
              )
            ))}
          {writable && create && result && (
            <RegistrationForm
              scope={scope}
              catalog={result.event_types}
              workspaces={orgWorkspaces}
              close={() => setCreate(false)}
            />
          )}
        </>
      )}
    </div>
  );
}
