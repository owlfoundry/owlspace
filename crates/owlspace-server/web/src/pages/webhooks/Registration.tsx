import { useState } from "react";
import { api, ensureOk } from "../../api/session";
import { type Scope } from "../../api/workspace";
import { Button, Pill } from "../../components/ui";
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
  defaults,
  entry,
  catalog,
  writable,
  canDelete,
}: {
  scope: Scope;
  defaults: boolean;
  entry: Webhook;
  catalog: string[];
  writable: boolean;
  canDelete: boolean;
}) {
  const [mode, setMode] = useState<"edit" | "deliveries" | "delete">();
  return (
    <li className="collab-item">
      <div className="row spread collab-wrap">
        <strong className="collab-name">{entry.url}</strong>
        <Pill>{entry.enabled ? "Enabled" : "Disabled"}</Pill>
      </div>
      <div className="row collab-wrap" aria-label="Subscribed events">
        {entry.event_types.map((value) => (
          <Pill key={value}>{value}</Pill>
        ))}
      </div>
      <div className="row collab-wrap">
        <Button onClick={() => setMode("deliveries")}>Delivery history</Button>
        {writable && (
          <Button onClick={() => setMode("edit")}>Edit webhook</Button>
        )}
        {canDelete && (
          <Button variant="quiet-danger" onClick={() => setMode("delete")}>
            Delete webhook
          </Button>
        )}
      </div>
      {mode === "deliveries" && (
        <Deliveries
          scope={scope}
          defaults={defaults}
          entry={entry}
          close={() => setMode(undefined)}
        />
      )}
      {mode === "edit" && (
        <RegistrationForm
          scope={scope}
          defaults={defaults}
          entry={entry}
          catalog={catalog}
          close={() => setMode(undefined)}
        />
      )}
      {mode === "delete" && (
        <RevisionDelete
          revision={entry.revision}
          close={() => setMode(undefined)}
          title="Delete webhook"
          label="Delete webhook"
          refresh={() => refreshHooks(scope, defaults)}
          remove={async (revision) => {
            const query = { expected_revision: revision };
            const result = defaults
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
          <p>
            Delete <strong>{entry.url}</strong> and its delivery history?
          </p>
        </RevisionDelete>
      )}
    </li>
  );
}
