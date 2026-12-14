import { ValidationError } from "../../i18n/validation-error.ts";
import { useState } from "react";
import { cloudBaseUrl, cloudOrg, connectionUpdate } from "../../api/cloud";
import { cloudWorkspaceSelection } from "../../api/machine-scope";
import { workspaceCapabilities } from "../../api/capabilities";
import { api, type Schema } from "../../api/session";
import {
  Button,
  Dialog,
  Field,
  Input,
  Checkbox,
  SegmentedControl,
} from "../../components/ui";
import { authorizedData, OperationForm } from "../../components/ui/Operations";
import { field } from "../../components/ui/action";
import type { Org } from "../../routes";
import { useLocale } from "../../i18n/provider";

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
  const [pending, setPending] = useState(false);
  return (
    <Dialog
      title={t("cloud.edit")}
      kind="machine-setup"
      open
      close={props.close}
      dismissible={!pending}
    >
      <ConnectionFields {...props} onPendingChange={setPending} />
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
  cancel,
}: ConnectionFormProps & {
  onPendingChange: (_pending: boolean) => void;
  cancel?: () => void;
}) {
  const { t } = useLocale();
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
  const [advanced, setAdvanced] = useState(!!connection?.external_scope_id);
  const [moreWorkspaces, setMoreWorkspaces] = useState(false);
  const [rotate, setRotate] = useState(false);
  const [dirty, setDirty] = useState(false);
  return (
    <OperationForm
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
        const name = field(data, "name").trim();
        const baseUrl = field(data, "base_url").trim();
        const scope = field(data, "external_scope_id").trim();
        const key = field(data, "api_key").trim();
        if (connection) {
          const body = connectionUpdate(connection, {
            name,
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
            name,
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
          onChange={() => setDirty(true)}
        >
          <Field label={t("cloud.connectionName")}>
            <Input
              controlSize="full"
              name="name"
              defaultValue={connection?.name}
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
                className="machine-disclosure"
                aria-expanded={advanced}
                disabled={locked}
                onClick={() => setAdvanced(!advanced)}
              >
                {t("runtime.optionalAdvanced")}
              </Button>
              <div hidden={!advanced}>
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
          {!connection && org.workspaces.length > 1 && (
            <fieldset className="machine-form-disclosure stack">
              <legend>{t("runtime.workspaceScope")}</legend>
              <SegmentedControl
                label={t("runtime.workspaceScope")}
                disabled={locked}
                value={workspaceScope}
                onChange={setWorkspaceScope}
                options={[
                  {
                    value: "selected_workspaces",
                    label: t("runtime.thisWorkspace"),
                  },
                  {
                    value: "all_workspaces",
                    label: t("runtime.allWorkspaces"),
                  },
                ]}
              />
              {workspaceScope === "all_workspaces" ? (
                <p className="muted">{t("runtime.autoIncludeWorkspaces")}</p>
              ) : (
                <>
                  <p className="muted">
                    {workspaces.length
                      ? t("runtime.workspaceSelectionCount", {
                          count: workspaces.length,
                        })
                      : t("runtime.unassignedMachine")}
                  </p>
                  <Button
                    variant="quiet"
                    className="machine-disclosure"
                    aria-expanded={moreWorkspaces}
                    disabled={locked}
                    onClick={() => setMoreWorkspaces(!moreWorkspaces)}
                  >
                    {t("runtime.chooseWorkspaces")}
                  </Button>
                  {moreWorkspaces && writable.length > 0 && (
                    <div className="scope-choices">
                      {writable.map((item) => (
                        <label
                          key={item.workspace_id}
                          className="row scope-choice"
                        >
                          <Checkbox
                            checked={workspaces.includes(item.workspace_id)}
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
                          {item.name}
                        </label>
                      ))}
                    </div>
                  )}
                </>
              )}
            </fieldset>
          )}
        </fieldset>
      )}
    </OperationForm>
  );
}
