import { ValidationError } from "../../i18n/validation-error.ts";
import { useState } from "react";
import { cloudBaseUrl, cloudOrg, connectionUpdate } from "../../api/cloud";
import { workspaceCapabilities } from "../../api/capabilities";
import { api, type Schema } from "../../api/session";
import {
  Dialog,
  Field,
  Input,
  MultiSelect,
  ToggleSwitch,
} from "../../components/ui";
import {
  authorizedData,
  localOnly,
  VerifiedForm,
  type AuthModes,
} from "../../components/ui/Operations";
import { field } from "../../components/ui/action";
import type { Org } from "../../routes";
import { providers } from "./providers";
import { useLocale } from "../../i18n/provider";

export function ConnectionForm({
  org,
  kind,
  modes,
  connection,
  workspace,
  close,
  done,
}: {
  org: Org;
  kind: Schema<"CloudProviderKind">;
  modes: AuthModes;
  connection?: Schema<"CloudConnection">;
  workspace?: string;
  close: () => void;
  done: (_connection: Schema<"CloudConnection">, _rotated?: boolean) => void;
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
  const [rotate, setRotate] = useState(false);
  const [pending, setPending] = useState(false);
  return (
    <Dialog
      title={`${connection ? "Edit" : "Connect"} ${t(providers[kind].label)}`}
      open
      close={close}
      dismissible={!pending}
    >
      <VerifiedForm
        local={localOnly(modes)}
        label={
          connection
            ? t("connectionForms.saveConnection")
            : t("connectionForms.connect")
        }
        onPendingChange={setPending}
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
            if (!Object.keys(body).length) {
              close();
              return;
            }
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
              workspace_ids: workspaces,
            };
            if (kind === "a13n_service") {
              const address = cloudBaseUrl(baseUrl);
              if (!address) throw new ValidationError("validation.cloudUrl");
              body.base_url = address;
            }
            if (kind !== "openai_agents" && scope)
              body.external_scope_id = scope;
            done(
              authorizedData(
                await api.POST(`${cloudOrg}/connections`, {
                  params: { path: { org: org.organization_id } },
                  body,
                }),
              ),
            );
          }
        }}
      >
        {(locked) => (
          <fieldset className="operation-fieldset stack" disabled={locked}>
            <Field label={t("cloud.connectionName")}>
              <Input name="name" defaultValue={connection?.name} required />
            </Field>
            {kind === "a13n_service" && (
              <Field label={t("cloud.serviceUrl")}>
                <Input
                  name="base_url"
                  type="url"
                  defaultValue={connection?.base_url}
                  placeholder="https://agents.example.net/service"
                  required
                />
              </Field>
            )}
            {kind !== "openai_agents" && (
              <Field
                label={
                  kind === "a13n_service"
                    ? t("connectionForms.workspaceId")
                    : t("connectionForms.anthropicWorkspaceId")
                }
              >
                <Input
                  name="external_scope_id"
                  defaultValue={connection?.external_scope_id ?? ""}
                />
              </Field>
            )}
            {connection && (
              <div className="row">
                <ToggleSwitch
                  checked={rotate}
                  onChange={(event) => setRotate(event.currentTarget.checked)}
                  disabled={locked}
                  aria-label={t("cloud.rotateKey")}
                />{" "}
                {t("cloud.rotateKey")}
              </div>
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
                  name="api_key"
                  type="password"
                  autoComplete="off"
                  required
                />
              </Field>
            )}
            {!connection && (
              <Field label={t("cloud.attachWorkspaces")}>
                <MultiSelect
                  disabled={locked}
                  values={workspaces}
                  onValuesChange={setWorkspaces}
                  options={writable.map((item) => ({
                    value: item.workspace_id,
                    label: item.name,
                  }))}
                  placeholder={t("cloud.noWorkspaces")}
                />
              </Field>
            )}
          </fieldset>
        )}
      </VerifiedForm>
    </Dialog>
  );
}
