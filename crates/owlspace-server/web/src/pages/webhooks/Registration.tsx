import type { WebhookScope } from "./model";
import { useLocale } from "../../i18n/provider";
import { useState } from "react";
import { api, ensureOk } from "../../api/session";
import { Button, Pill } from "../../components/ui";
import { ActionMenu } from "../../components/ui/ActionMenu";
import { RevisionDelete } from "../../components/ui/RevisionDialogs";
import {
  type Webhook,
  refreshHooks,
  orgRegistration,
  wsRegistration,
} from "./model";
import { Deliveries } from "./DeliveryHistory";
import { RegistrationForm } from "./WebhookDialog";

export function Registration({
  scope,
  entry,
  catalog,
  writable,
  canDelete,
}: {
  scope: WebhookScope;
  entry: Webhook;
  catalog: string[];
  writable: boolean;
  canDelete: boolean;
}) {
  const { t } = useLocale();
  const [mode, setMode] = useState<"edit" | "deliveries" | "delete">();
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
      {mode === "edit" && (
        <RegistrationForm
          scope={scope}
          entry={entry}
          catalog={catalog}
          close={() => setMode(undefined)}
        />
      )}
      {mode === "delete" && (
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
