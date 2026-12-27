import { useId, useState, type ReactNode } from "react";
import { Button, ErrorState, Icon } from "../../components/ui";
import { updateCloudConnection } from "../cloud/Connections";
import { ProviderIcon, ProviderLabel } from "../cloud/providers";
import { ConnectionFields } from "../cloud/ConnectionForms";
import { type Schema } from "../../api/session";
import { useLocale } from "../../i18n/provider";
import type { WorkspaceProps } from "../Workspace";

const kinds = [
  "a13n_service",
  "anthropic_managed",
  "openai_agents",
] as const satisfies readonly Schema<"CloudProviderKind">[];

export function AddCloudMachine({
  org,
  workspace,
  close,
  changed,
  addAgent,
  onLock,
  render,
}: Pick<WorkspaceProps, "org"> & {
  workspace?: WorkspaceProps["workspace"] | undefined;
  close: () => void;
  changed: () => void;
  onLock: (_pending: boolean) => void;
  addAgent?: (_id: string) => void;
  render?: (
    _content: ReactNode,
    _footer?: ReactNode,
    _alert?: ReactNode,
  ) => ReactNode;
}) {
  const { t } = useLocale();
  const formId = useId();
  const [provider, setProvider] =
    useState<Schema<"CloudProviderKind">>("a13n_service");
  const [pending, setPending] = useState(false);
  const [formError, setFormError] = useState<unknown>(null);
  const [created, setCreated] = useState<Schema<"CloudConnection">>();
  const workspaces = org.workspaces.filter((item) =>
    created?.workspace_ids.includes(item.workspace_id),
  );
  const useDialogFooter = Boolean(render);
  const content = created ? (
    <div className="stack">
      <p role="status">
        {t("runtime.connectionSavedUnverified", { name: created.name })}
      </p>
      <p className="muted">
        {workspaces?.length
          ? t("runtime.connectionAttached", {
              names: workspaces.map((item) => item.name).join(", "),
            })
          : t("runtime.connectionNotAttached")}
      </p>
      {!useDialogFooter && (
        <div className="form-actions">
          <Button onClick={close}>{t("common.close")}</Button>
          {workspace &&
            addAgent &&
            created.workspace_ids.includes(workspace.workspace_id) && (
              <Button
                variant="primary"
                onClick={() => addAgent(created.machine_id)}
              >
                {t("runtime.addAgent")}
              </Button>
            )}
        </div>
      )}
    </div>
  ) : (
    <div className="stack">
      <fieldset
        className="operation-fieldset cloud-provider-grid"
        disabled={pending}
      >
        <legend className="sr-only">{t("runtime.machineProvider")}</legend>
        {kinds.map((kind) => (
          <label key={kind} className="cloud-provider-card">
            <input
              type="radio"
              name="connection-provider"
              className="sr-only"
              checked={provider === kind}
              onChange={() => setProvider(kind)}
            />
            <ProviderIcon kind={kind} />
            <strong>
              <ProviderLabel kind={kind} />
            </strong>
            {provider === kind && (
              <Icon name="check" className="provider-check" />
            )}
          </label>
        ))}
      </fieldset>
      <ConnectionFields
        org={org}
        kind={provider}
        formId={useDialogFooter ? formId : undefined}
        hideActions={useDialogFooter}
        hideError={useDialogFooter}
        onErrorChange={useDialogFooter ? setFormError : undefined}
        {...(workspace ? { workspace: workspace.workspace_id } : {})}
        cancel={useDialogFooter ? undefined : close}
        onPendingChange={(locked) => {
          setPending(locked);
          onLock(locked);
        }}
        done={(connection) => {
          setFormError(null);
          updateCloudConnection(org.organization_id, connection);
          setCreated(connection);
          changed();
        }}
      />
    </div>
  );

  const footer = created ? (
    <>
      <Button onClick={close}>{t("common.close")}</Button>
      {workspace &&
        addAgent &&
        created.workspace_ids.includes(workspace.workspace_id) && (
          <Button
            variant="primary"
            onClick={() => addAgent(created.machine_id)}
          >
            {t("runtime.addAgent")}
          </Button>
        )}
    </>
  ) : (
    <>
      <Button disabled={pending} onClick={close}>
        {t("common.cancel")}
      </Button>
      <Button type="submit" form={formId} variant="primary" disabled={pending}>
        {pending ? t("auth.saving") : t("connectionForms.connect")}
      </Button>
    </>
  );

  const alert =
    !created && formError ? <ErrorState error={formError} /> : undefined;

  return render ? render(content, footer, alert) : content;
}
