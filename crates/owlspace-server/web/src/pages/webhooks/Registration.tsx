import type { WebhookScope } from "./model";
import { useLocale } from "../../i18n/provider";
import { useEffect, useState } from "react";
import { api, ensureOk } from "../../api/session";
import { Button, Pill } from "../../components/ui";
import { ActionMenu } from "../../components/ui/ActionMenu";
import { RevisionDelete } from "../../components/ui/RevisionDialogs";
import type { Workspace } from "../../routes";
import {
  type Webhook,
  refreshHooks,
  resolveWorkspaceTargets,
  orgRegistration,
  wsRegistration,
} from "./model";
import { Deliveries } from "./DeliveryHistory";
import { RegistrationForm } from "./WebhookDialog";

const MAX_TARGET_PILLS = 3;

export function Registration({
  scope,
  entry,
  catalog,
  workspaces,
  writable,
  canDelete,
}: {
  scope: WebhookScope;
  entry: Webhook;
  catalog: string[];
  workspaces?: readonly Workspace[] | undefined;
  writable: boolean;
  canDelete: boolean;
}) {
  const { t } = useLocale();
  const [mode, setMode] = useState<"edit" | "deliveries" | "delete">();
  useEffect(() => {
    if (mode === "edit" && !writable) setMode(undefined);
    if (mode === "delete" && !canDelete) setMode(undefined);
  }, [mode, writable, canDelete]);
  const isOrgScope = !("workspace" in scope);
  const resolvedTargets = isOrgScope
    ? resolveWorkspaceTargets(entry.target_workspace_ids, workspaces ?? [])
    : null;
  return (
    <li className="collab-item">
      <div className="row spread collab-wrap">
        <div className="row collab-wrap operation-wrap">
          <strong className="collab-name">
            <bdi dir="ltr">{entry.url}</bdi>
          </strong>
          <span className="muted">
            {t(entry.enabled ? "webhook.enabled" : "webhook.disabled")}
          </span>
        </div>
        <div className="row collab-wrap">
          <Button
            variant="quiet"
            size="sm"
            onClick={() => setMode("deliveries")}
          >
            {t("deliveryHistory.deliveryHistory")}
          </Button>
          {(writable || canDelete) && (
            <ActionMenu label={t("webhook.actions", { endpoint: entry.url })}>
              {writable && (
                <Button variant="quiet" onClick={() => setMode("edit")}>
                  {t("registration.editWebhook")}
                </Button>
              )}
              {canDelete && (
                <Button
                  variant="quiet-danger"
                  onClick={() => setMode("delete")}
                >
                  {t("registration.deleteWebhook")}
                </Button>
              )}
            </ActionMenu>
          )}
        </div>
      </div>
      {isOrgScope && (
        <div
          className="row collab-wrap"
          aria-label={t("webhooks.targetWorkspaces")}
        >
          <span className="meta">{t("webhooks.targetWorkspaces")}:</span>
          {resolvedTargets === null ? (
            <Pill>{t("webhooks.allInheritingWorkspaces")}</Pill>
          ) : (
            <>
              {resolvedTargets.slice(0, MAX_TARGET_PILLS).map((target) => (
                <Pill
                  key={target.id}
                  tone={target.listed ? "neutral" : "warning"}
                >
                  {target.listed ? (
                    target.archived ? (
                      t("webhooks.archivedPausedShort", { name: target.name })
                    ) : (
                      <bdi>{target.name}</bdi>
                    )
                  ) : (
                    <code>{target.id}</code>
                  )}
                </Pill>
              ))}
              {resolvedTargets.length > MAX_TARGET_PILLS && (
                <Pill>
                  {t("webhooks.moreWorkspaces", {
                    count: resolvedTargets.length - MAX_TARGET_PILLS,
                  })}
                </Pill>
              )}
            </>
          )}
        </div>
      )}
      <div
        className="row collab-wrap"
        aria-label={t("eventPicker.subscribedEvents")}
      >
        {entry.event_types.map((value) => (
          <Pill key={value}>{value}</Pill>
        ))}
      </div>
      {mode === "deliveries" && (
        <Deliveries
          scope={scope}
          entry={entry}
          close={() => setMode(undefined)}
        />
      )}
      {mode === "edit" && writable && (
        <RegistrationForm
          scope={scope}
          entry={entry}
          catalog={catalog}
          workspaces={workspaces}
          close={() => setMode(undefined)}
        />
      )}
      {mode === "delete" && canDelete && (
        <RevisionDelete
          revision={entry.revision}
          close={() => setMode(undefined)}
          title={t("registration.deleteWebhook")}
          label={t("registration.deleteWebhook")}
          refresh={() => refreshHooks(scope)}
          remove={async (revision) => {
            const query = { expected_revision: revision };
            const result = !("workspace" in scope)
              ? await api.DELETE(orgRegistration, {
                  params: {
                    path: { org: scope.org, webhook: entry.id },
                    query,
                  },
                })
              : await api.DELETE(wsRegistration, {
                  params: { path: { ...scope, webhook: entry.id }, query },
                });
            ensureOk(result.response);
          }}
        >
          <p>{t("webhook.deleteNamed", { endpoint: entry.url })}</p>
        </RevisionDelete>
      )}
    </li>
  );
}
