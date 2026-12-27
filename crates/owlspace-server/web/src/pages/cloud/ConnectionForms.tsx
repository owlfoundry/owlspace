import { ValidationError } from "../../i18n/validation-error.ts";
import { useId, useState } from "react";
import { cloudBaseUrl, cloudOrg, connectionUpdate } from "../../api/cloud";
import { cloudWorkspaceSelection } from "../../api/machine-scope";
import { workspaceCapabilities } from "../../api/capabilities";
import { api, type Schema } from "../../api/session";
import {
  Button,
  Checkbox,
  Dialog,
  Field,
  Icon,
  Input,
  SegmentedControl,
} from "../../components/ui";
import { authorizedData, OperationForm } from "../../components/ui/Operations";
import { field } from "../../components/ui/action";
import type { Org } from "../../routes";
import { useLocale } from "../../i18n/provider";
import { providers } from "./providers";

type ConnectionFormProps = {
  org: Org;
  kind: Schema<"CloudProviderKind">;

  connection?: Schema<"CloudConnection">;
  workspace?: string;
  done: (_connection: Schema<"CloudConnection">, _rotated?: boolean) => void;
};

export function ConnectionForm(
  props: ConnectionFormProps & { close: () => void },
) {
  const { t } = useLocale();
  const formId = useId();
  const [pending, setPending] = useState(false);
  const [dirty, setDirty] = useState(false);
  return (
    <Dialog
      title={t("cloud.edit")}
      kind="connection-setup"
      open
      close={props.close}
      dismissible={!pending}
      footer={
        <>
          <Button disabled={pending} onClick={props.close}>
            {t("common.cancel")}
          </Button>
          <Button
            type="submit"
            form={formId}
            variant="primary"
            disabled={pending || !dirty}
          >
            {pending ? t("auth.saving") : t("connectionForms.saveConnection")}
          </Button>
        </>
      }
    >
      <ConnectionFields
        {...props}
        formId={formId}
        hideActions
        onPendingChange={setPending}
        onDirtyChange={setDirty}
      />
    </Dialog>
  );
}

export function ConnectionFields({
  org,
  kind,
  connection,
  workspace,
  done,
  onPendingChange,
  onDirtyChange,
  cancel,
  formId,
  hideActions = false,
}: ConnectionFormProps & {
  onPendingChange: (_pending: boolean) => void;
  onDirtyChange?: (_dirty: boolean) => void;
  cancel?: (() => void) | undefined;
  formId?: string | undefined;
  hideActions?: boolean;
}) {
  const { t } = useLocale();
  const scopeHeadingId = useId();
  const writable = org.workspaces.filter(
    (candidate) => workspaceCapabilities(org, candidate).workspaceWrite,
  );
  const [workspaces, setWorkspaces] = useState(
    workspace && writable.some((item) => item.workspace_id === workspace)
      ? [workspace]
      : [],
  );
  const [workspaceScope, setWorkspaceScope] = useState<
    Schema<"CloudWorkspaceScope">
  >("selected_workspaces");
  const defaultProviderName = (target: Schema<"CloudProviderKind">) =>
    t(providers[target].label);
  const [name, setName] = useState(
    () => connection?.name ?? defaultProviderName(kind),
  );
  const [nameCustomized, setNameCustomized] = useState(Boolean(connection));
  const [advanced, setAdvanced] = useState(!!connection?.external_scope_id);
  const [previousKind, setPreviousKind] = useState(kind);
  if (previousKind !== kind) {
    setPreviousKind(kind);
    if (!connection && !nameCustomized) setName(defaultProviderName(kind));
    if (kind === "openai_agents" && advanced) setAdvanced(false);
  }
  const [rotate, setRotate] = useState(false);
  const [dirty, setDirty] = useState(false);
  const markDirty = () => {
    setDirty(true);
    onDirtyChange?.(true);
  };
  return (
    <OperationForm
      formId={formId}
      hideActions={hideActions}
      label={
        connection
          ? t("connectionForms.saveConnection")
          : t("connectionForms.connect")
      }
      onPendingChange={onPendingChange}
      alternative={(locked) =>
        cancel && (
          <Button disabled={locked} onClick={cancel}>
            {t("common.cancel")}
          </Button>
        )
      }
      disabled={!!connection && !dirty}
      onSubmit={async (data) => {
        const submittedName = field(data, "name").trim();
        const baseUrl = field(data, "base_url").trim();
        const scope = field(data, "external_scope_id").trim();
        const key = field(data, "api_key").trim();
        if (connection) {
          const body = connectionUpdate(connection, {
            name: submittedName,
            baseUrl,
            scope,
            key,
          });
          if (!Object.keys(body).length) return;
          done(
            authorizedData(
              await api.PATCH(`${cloudOrg}/connections/{machine_id}`, {
                params: {
                  path: {
                    org: org.organization_id,
                    machine_id: connection.machine_id,
                  },
                },
                body,
              }),
            ),
            !!body.api_key,
          );
        } else {
          const body: Schema<"CloudConnectionCreate"> = {
            name: submittedName,
            provider_kind: kind,
            api_key: key,
            ...cloudWorkspaceSelection(workspaceScope, workspaces),
          };
          if (kind === "a13n_service") {
            const address = cloudBaseUrl(baseUrl);
            if (!address) throw new ValidationError("validation.cloudUrl");
            body.base_url = address;
          }
          if (kind !== "openai_agents" && scope) body.external_scope_id = scope;
          done(
            authorizedData(
              await api.POST(`${cloudOrg}/connections`, {
                params: { path: { org: org.organization_id } },
                body,
              }),
            ),
            false,
          );
        }
      }}
    >
      {(locked) => (
        <fieldset
          className="operation-fieldset stack"
          disabled={locked}
          onChange={markDirty}
        >
          <Field label={t("cloud.connectionName")}>
            <Input
              controlSize="full"
              name="name"
              value={name}
              onChange={(event) => {
                const next = event.currentTarget.value;
                setName(next);
                setNameCustomized(next.trim().length > 0);
                markDirty();
              }}
              required
            />
          </Field>
          {kind === "a13n_service" && (
            <Field label={t("cloud.serviceUrl")}>
              <Input
                controlSize="full"
                name="base_url"
                type="url"
                defaultValue={connection?.base_url}
                placeholder="https://agents.example.net/service"
                required
              />
            </Field>
          )}
          {connection && (
            <label className="row scope-choice">
              <Checkbox
                checked={rotate}
                onChange={(event) => setRotate(event.currentTarget.checked)}
                disabled={locked}
                aria-label={t("cloud.rotateKey")}
              />{" "}
              {t("cloud.rotateKey")}
            </label>
          )}
          {rotate && <p className="callout">{t("cloud.rotateKeyWarning")}</p>}
          {(!connection || rotate) && (
            <Field
              label={
                connection
                  ? t("connectionForms.newApiKey")
                  : t("connectionForms.apiKey")
              }
            >
              <Input
                controlSize="full"
                name="api_key"
                type="password"
                autoComplete="off"
                required
              />
            </Field>
          )}
          {kind !== "openai_agents" && (
            <div className="machine-form-disclosure">
              <Button
                variant="quiet"
                size="sm"
                className="machine-disclosure"
                aria-expanded={advanced}
                disabled={locked}
                onClick={() => setAdvanced(!advanced)}
              >
                <span>{t("runtime.optionalAdvanced")}</span>
                <Icon
                  name="chevron"
                  className={
                    advanced
                      ? "disclosure-chevron disclosure-chevron--open"
                      : "disclosure-chevron"
                  }
                />
              </Button>
              <div hidden={!advanced} className="machine-disclosure-body">
                <Field
                  label={t(
                    kind === "a13n_service"
                      ? "connectionForms.workspaceId"
                      : "connectionForms.anthropicWorkspaceId",
                  )}
                >
                  <Input
                    controlSize="full"
                    name="external_scope_id"
                    defaultValue={connection?.external_scope_id ?? ""}
                  />
                </Field>
              </div>
            </div>
          )}
          {!connection && (
            <div
              className="workspace-scope-field"
              role="group"
              aria-labelledby={scopeHeadingId}
            >
              <div className="workspace-scope-head">
                <span id={scopeHeadingId} className="workspace-scope-label">
                  {t("runtime.workspaceScope")}
                </span>
                {workspaceScope === "selected_workspaces" && (
                  <span className="workspace-scope-count">
                    {workspaces.length
                      ? t("runtime.workspaceSelectionCount", {
                          count: workspaces.length,
                        })
                      : t("runtime.unassignedMachine")}
                  </span>
                )}
              </div>
              <SegmentedControl
                label={t("runtime.workspaceScope")}
                value={workspaceScope}
                disabled={locked}
                onChange={setWorkspaceScope}
                options={[
                  {
                    value: "all_workspaces",
                    label: t("runtime.allWorkspaces"),
                  },
                  {
                    value: "selected_workspaces",
                    label: t("runtime.selectedWorkspaces"),
                  },
                ]}
              />
              {workspaceScope === "all_workspaces" ? (
                <p className="muted onboarding-hint">
                  {t("runtime.autoIncludeWorkspaces")}
                </p>
              ) : writable.length > 0 ? (
                <div className="workspace-scope-list">
                  {writable.map((item) => (
                    <label
                      key={item.workspace_id}
                      className="workspace-scope-item"
                    >
                      <Checkbox
                        checked={workspaces.includes(item.workspace_id)}
                        disabled={locked}
                        onChange={(event) => {
                          const checked = event.currentTarget.checked;
                          setWorkspaces((current) =>
                            checked
                              ? [...current, item.workspace_id]
                              : current.filter(
                                  (id) => id !== item.workspace_id,
                                ),
                          );
                        }}
                      />
                      <span>{item.name}</span>
                    </label>
                  ))}
                </div>
              ) : (
                <p className="muted onboarding-hint">
                  {t("runtime.unassignedMachine")}
                </p>
              )}
            </div>
          )}
        </fieldset>
      )}
    </OperationForm>
  );
}
