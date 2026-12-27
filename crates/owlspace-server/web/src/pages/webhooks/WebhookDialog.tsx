import type { WebhookScope } from "./model";
import { ValidationError } from "../../i18n/validation-error.ts";
import { useLocale } from "../../i18n/provider";
import { draftLocked } from "../../components/ui/draft-lock";
import { useState } from "react";
import { EventPicker } from "./EventPicker";
import {
  FormActions,
  MultiSelect,
  SegmentedControl,
  SettingsCard,
  SettingRow,
} from "../../components/ui";
import { api, required } from "../../api/session";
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
import type { Workspace } from "../../routes";
import {
  type Webhook,
  normalizeWorkspaceIds,
  orgRegistration,
  resolveWorkspaceTargets,
  sameWorkspaceTarget,
  wsRegistration,
  refreshHooks,
  orgApi,
  wsApi,
} from "./model";

export function RegistrationForm({
  scope,
  catalog,
  workspaces = [],
  entry: latest,
  close,
}: {
  scope: WebhookScope;
  catalog: string[];
  workspaces?: readonly Workspace[] | undefined;
  entry?: Webhook;
  close: () => void;
}) {
  const { t } = useLocale();
  const action = useAction();
  const [showSecret, setShowSecret] = useState(false);
  const draft = useRevisionDraft(latest);
  const locked = draftLocked(action.pending, draft.conflicted);
  const entry = draft.initial;
  const isOrgScope = !("workspace" in scope);
  const [targetMode, setTargetMode] = useState<"all" | "selected">(() =>
    isOrgScope && entry?.target_workspace_ids != null ? "selected" : "all",
  );
  const [selectedWorkspaces, setSelectedWorkspaces] = useState<string[]>(() =>
    isOrgScope && entry?.target_workspace_ids
      ? normalizeWorkspaceIds(entry.target_workspace_ids)
      : [],
  );
  const [scopeEdited, setScopeEdited] = useState(false);
  const knownWorkspaceIds = new Set(
    workspaces.map((space) => space.workspace_id),
  );
  const unlistedSelected = selectedWorkspaces.filter(
    (id) => !knownWorkspaceIds.has(id),
  );
  const workspaceOptions = [
    ...workspaces.map((space) => ({
      value: space.workspace_id,
      label:
        space.lifecycle === "archived"
          ? t("webhooks.archivedPausedShort", { name: space.name })
          : space.name,
      ...(space.lifecycle === "archived"
        ? { description: t("webhooks.archivedPaused") }
        : {}),
      keywords: `${space.name} ${space.workspace_id}`,
      group: t(
        space.lifecycle === "archived"
          ? "runtime.archivedWorkspacesGroup"
          : "runtime.activeWorkspacesGroup",
      ),
    })),
    ...unlistedSelected.map((id) => ({
      value: id,
      label: id,
      description: t("webhooks.unlistedWorkspace"),
      keywords: id,
      group: t("webhooks.unlistedWorkspace"),
    })),
  ];
  const formatTargetSummary = (targetIds: readonly string[] | null) => {
    const resolved = resolveWorkspaceTargets(targetIds, workspaces);
    if (resolved === null) return t("webhooks.allInheritingWorkspaces");
    return resolved
      .map((item) =>
        item.listed && item.archived
          ? t("webhooks.archivedPausedShort", { name: item.name })
          : item.name,
      )
      .join(", ");
  };
  return (
    <Dialog
      open
      close={close}
      title={
        entry ? t("registration.editWebhook") : t("webhooks.createWebhook")
      }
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
              throw new ValidationError("validation.webhookEvents");
            });
            return;
          }
          const normalizedWorkspaces =
            normalizeWorkspaceIds(selectedWorkspaces);
          if (
            isOrgScope &&
            targetMode === "selected" &&
            !normalizedWorkspaces.length &&
            (!entry || scopeEdited)
          ) {
            void action.run(async () => {
              throw new ValidationError("validation.webhookWorkspaces");
            });
            return;
          }
          const signing_secret = field(data, "signing_secret").trim();
          setShowSecret(false);
          data.delete("signing_secret");
          const url = field(data, "url").trim();
          void action.run(async () => {
            if (entry) {
              const desiredTargets =
                targetMode === "all" ? null : normalizedWorkspaces;
              const includeTargets =
                isOrgScope &&
                scopeEdited &&
                (!sameWorkspaceTarget(
                  desiredTargets,
                  entry.target_workspace_ids,
                ) ||
                  !sameWorkspaceTarget(
                    desiredTargets,
                    latest?.target_workspace_ids ?? null,
                  ));
              const body = {
                expected_revision: draft.revision ?? entry.revision,
                event_types,
                enabled,
                ...(signing_secret ? { signing_secret } : {}),
                ...(includeTargets
                  ? { target_workspace_ids: desiredTargets }
                  : {}),
              };
              const result = !("workspace" in scope)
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
                await refreshHooks(scope);
                return;
              }
              required(result);
            } else {
              const body = {
                url,
                signing_secret,
                enabled,
                event_types,
                ...(isOrgScope && targetMode === "selected"
                  ? { target_workspace_ids: normalizedWorkspaces }
                  : {}),
              };
              required(
                !("workspace" in scope)
                  ? await api.POST(orgApi, {
                      params: { path: { org: scope.org } },
                      body,
                    })
                  : await api.POST(wsApi, { params: { path: scope }, body }),
              );
            }
            close();
            await refreshHooks(scope);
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
                {t("webhookDialog.toChangeTheDestinationUrlCreateA")}
              </span>
            </p>
          ) : (
            <Field label={t("webhookDialog.httpsDestination")}>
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
            title={t("webhookDialog.deliverySettings")}
            detail={t("webhookDialog.owlspaceSignsEachOutboundPayloadWithYour")}
          >
            <SettingRow
              label={
                entry
                  ? t("webhookDialog.replaceSigningSecret")
                  : t("cloud.signingSecret")
              }
              hint={
                entry
                  ? t("webhookDialog.leaveBlankToKeepTheExistingKey")
                  : t(
                      "webhookDialog.enter43Base64UrlCharactersWithoutPaddingKeep",
                    )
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
                    showSecret
                      ? t("webhookDialog.hideSigningSecret")
                      : t("webhookDialog.showSigningSecret")
                  }
                  aria-pressed={showSecret}
                  onClick={() => setShowSecret(!showSecret)}
                >
                  {showSecret
                    ? t("webhookDialog.hide")
                    : t("webhookDialog.show")}
                </Button>
              </div>
            </SettingRow>
            <EventPicker
              catalog={catalog}
              initial={entry?.event_types ?? []}
              disabled={action.pending}
            />
            {isOrgScope && (
              <SettingRow
                label={t("webhooks.targetWorkspaces")}
                hint={t("webhooks.targetWorkspacesHint")}
              >
                <div className="stack webhook-target-control">
                  <SegmentedControl
                    label={t("webhooks.targetWorkspaces")}
                    value={targetMode}
                    disabled={action.pending}
                    onChange={(next) => {
                      setScopeEdited(true);
                      setTargetMode(next);
                    }}
                    options={[
                      {
                        value: "all",
                        label: t("webhooks.allInheritingWorkspaces"),
                      },
                      {
                        value: "selected",
                        label: t("webhooks.selectedWorkspaces"),
                      },
                    ]}
                  />
                  {targetMode === "selected" &&
                    (workspaceOptions.length > 0 ? (
                      <MultiSelect
                        placeholder={t("webhooks.chooseWorkspaces")}
                        disabled={action.pending}
                        options={workspaceOptions}
                        values={selectedWorkspaces}
                        onValuesChange={(next) => {
                          setScopeEdited(true);
                          setSelectedWorkspaces(next);
                        }}
                      />
                    ) : (
                      <p className="muted">
                        {t("webhooks.noSelectableWorkspaces")}
                      </p>
                    ))}
                  {targetMode === "selected" && unlistedSelected.length > 0 && (
                    <p className="meta" role="note">
                      {t("webhooks.unlistedWorkspacesNotice")}
                    </p>
                  )}
                </div>
              </SettingRow>
            )}
            <SettingRow
              label={t("common.yes")}
              hint={t("webhookDialog.deliverSubscribedEventsToThisEndpoint")}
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
            acceptLatest={() => {
              draft.acceptLatest();
              if (isOrgScope && !scopeEdited) {
                const nextTargets = latest.target_workspace_ids ?? null;
                setTargetMode(nextTargets != null ? "selected" : "all");
                setSelectedWorkspaces(
                  nextTargets ? normalizeWorkspaceIds(nextTargets) : [],
                );
              }
            }}
            refresh={() => refreshHooks(scope)}
          >
            <dl className="collab-facts">
              <dt>{t("deliveryHistory.status")}</dt>
              <dd>{latest.enabled ? t("common.yes") : t("common.no")}</dd>
              {isOrgScope && (
                <>
                  <dt>{t("webhooks.targetWorkspaces")}</dt>
                  <dd>{formatTargetSummary(latest.target_workspace_ids)}</dd>
                </>
              )}
              <dt>{t("eventPicker.subscribedEvents")}</dt>
              <dd>{latest.event_types.join(", ")}</dd>
            </dl>
          </EditConflict>
        )}
        <ErrorState error={action.error} />
        <FormActions>
          <Button type="submit" variant="primary" disabled={locked}>
            {entry
              ? t("webhookDialog.saveWebhook")
              : t("webhooks.createWebhook")}
          </Button>
        </FormActions>
      </form>
    </Dialog>
  );
}
