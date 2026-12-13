import { draftLocked } from "../../components/ui/draft-lock";
import { useState } from "react";
import { EventPicker } from "./EventPicker";
import { FormActions, SettingsCard, SettingRow } from "../../components/ui";
import { api, required } from "../../api/session";
import { type Scope } from "../../api/workspace";
import {
  Button,
  Dialog,
  ErrorState,
  Field,
  Input,
  ToggleSwitch,
} from "../../components/ui";
import { field, useAction, useRevisionDraft } from "../../components/ui/action";
import { EditConflict } from "../../components/ui/RevisionDialogs";
import {
  type Webhook,
  orgRegistration,
  wsRegistration,
  refreshHooks,
  orgApi,
  wsApi,
} from "./model";

export function RegistrationForm({
  scope,
  defaults,
  catalog,
  entry: latest,
  close,
}: {
  scope: Scope;
  defaults: boolean;
  catalog: string[];
  entry?: Webhook;
  close: () => void;
}) {
  const action = useAction();
  const [showSecret, setShowSecret] = useState(false);
  const draft = useRevisionDraft(latest);
  const locked = draftLocked(action.pending, draft.conflicted);
  const entry = draft.initial;
  return (
    <Dialog
      open
      close={close}
      title={entry ? "Edit webhook" : "Create webhook"}
      dismissible={!action.pending}
    >
      <form
        className="stack"
        onSubmit={(event) => {
          event.preventDefault();
          if (locked) return;
          const form = event.currentTarget;
          const data = new FormData(form);
          const event_types = catalog.filter((value) =>
            data.getAll("event").includes(value),
          );
          const enabled = data.get("enabled") === "on";
          if (!event_types.length) {
            void action.run(async () => {
              throw new Error("Choose at least one event.");
            });
            return;
          }
          const signing_secret = field(data, "signing_secret").trim();
          setShowSecret(false);
          data.delete("signing_secret");
          const url = field(data, "url").trim();
          void action.run(async () => {
            if (entry) {
              const body = {
                expected_revision: draft.revision ?? entry.revision,
                event_types,
                enabled,
                ...(signing_secret ? { signing_secret } : {}),
              };
              const result = defaults
                ? await api.PATCH(orgRegistration, {
                    params: { path: { org: scope.org, webhook: entry.id } },
                    body,
                  })
                : await api.PATCH(wsRegistration, {
                    params: { path: { ...scope, webhook: entry.id } },
                    body,
                  });
              if (result.response.status === 409) {
                draft.reject();
                await refreshHooks(scope, defaults);
                return;
              }
              required(result);
            } else {
              const body = { url, signing_secret, enabled, event_types };
              required(
                defaults
                  ? await api.POST(orgApi, {
                      params: { path: { org: scope.org } },
                      body,
                    })
                  : await api.POST(wsApi, { params: { path: scope }, body }),
              );
            }
            close();
            await refreshHooks(scope, defaults);
          });
        }}
      >
        <fieldset
          className="operation-fieldset stack"
          disabled={action.pending}
        >
          {entry ? (
            <p className="collab-name">
              <code>{entry.url}</code>
              <span className="meta">
                To change the destination URL, create a new webhook.
              </span>
            </p>
          ) : (
            <Field label="HTTPS destination">
              <Input
                name="url"
                type="url"
                placeholder="https://hooks.example.com/owlspace"
                required
                autoComplete="off"
              />
            </Field>
          )}
          <SettingsCard
            title="Delivery settings"
            detail="OwlSpace signs each outbound payload with your HMAC key."
          >
            <SettingRow
              label={entry ? "Replace signing secret" : "Signing secret"}
              hint={
                entry
                  ? "Leave blank to keep the existing key."
                  : "Enter 43 base64url characters without padding. Keep a copy in your receiver."
              }
            >
              <div className="secret-control">
                <Input
                  name="signing_secret"
                  type={showSecret ? "text" : "password"}
                  autoComplete="new-password"
                  required={!entry}
                  pattern={"[A-Za-z0-9_\\-]{43}"}
                  minLength={43}
                  maxLength={43}
                  spellCheck={false}
                />
                <Button
                  size="sm"
                  disabled={action.pending}
                  variant="quiet"
                  aria-label={
                    showSecret ? "Hide signing secret" : "Show signing secret"
                  }
                  aria-pressed={showSecret}
                  onClick={() => setShowSecret(!showSecret)}
                >
                  {showSecret ? "Hide" : "Show"}
                </Button>
              </div>
            </SettingRow>
            <EventPicker
              catalog={catalog}
              initial={entry?.event_types ?? []}
              disabled={action.pending}
            />
            <SettingRow
              label="Enabled"
              hint="Deliver subscribed events to this endpoint."
            >
              <ToggleSwitch
                name="enabled"
                disabled={action.pending}
                defaultChecked={entry?.enabled ?? true}
              />
            </SettingRow>
          </SettingsCard>
        </fieldset>
        {draft.conflicted && latest && draft.revision !== undefined && (
          <EditConflict
            revision={draft.revision}
            latestRevision={latest.revision}
            acceptLatest={draft.acceptLatest}
            refresh={() => refreshHooks(scope, defaults)}
          >
            <dl className="collab-facts">
              <dt>Status</dt>
              <dd>{latest.enabled ? "Enabled" : "Disabled"}</dd>
              <dt>Subscribed events</dt>
              <dd>{latest.event_types.join(", ")}</dd>
            </dl>
          </EditConflict>
        )}
        <ErrorState error={action.error} />
        <FormActions>
          <Button type="submit" variant="primary" disabled={locked}>
            {entry ? "Save webhook" : "Create webhook"}
          </Button>
        </FormActions>
      </form>
    </Dialog>
  );
}
