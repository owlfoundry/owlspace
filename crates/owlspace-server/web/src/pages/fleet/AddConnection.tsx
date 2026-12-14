import { useState } from "react";
import { Button, Dialog, Icon } from "../../components/ui";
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

export function AddConnection({
  org,
  workspace,
  close,
  changed,
  addAgent,
  attachedWorkspaces,
}: WorkspaceProps & {
  close: () => void;
  changed: () => void;
  attachedWorkspaces: (
    _id: string,
    _workspaces: readonly string[],
  ) => Promise<string[] | undefined>;
  addAgent?: (_id: string) => void;
}) {
  const { t } = useLocale();
  const [provider, setProvider] =
    useState<Schema<"CloudProviderKind">>("a13n_service");
  const [pending, setPending] = useState(false);
  const [created, setCreated] = useState<Schema<"CloudConnection">>();
  const [workspaces, setWorkspaces] = useState<string[]>();
  return (
    <Dialog
      title={t("runtime.addConnection")}
      open
      close={close}
      dismissible={!pending}
      kind="connection-setup"
    >
      {created ? (
        <div className="stack">
          <p role="status">
            {t("runtime.connectionReady", { name: created.name })}
          </p>
          <p className="muted">
            {workspaces?.length
              ? t("runtime.connectionAttached", {
                  names: workspaces.join(", "),
                })
              : workspaces
                ? t("runtime.connectionNotAttached")
                : t("runtime.attachmentUnknown")}
          </p>
          <div className="form-actions">
            <Button onClick={close}>{t("common.close")}</Button>
            {addAgent && (
              <Button
                variant="primary"
                onClick={() => addAgent(created.machine_id)}
              >
                {t("runtime.addAgent")}
              </Button>
            )}
          </div>
        </div>
      ) : (
        <div className="stack">
          <fieldset
            className="operation-fieldset cloud-provider-grid"
            disabled={pending}
          >
            <legend className="sr-only">{t("runtime.source")}</legend>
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
            key={provider}
            org={org}
            kind={provider}
            workspace={workspace.workspace_id}
            cancel={close}
            onPendingChange={setPending}
            done={(connection, _rotated, selected = []) => {
              updateCloudConnection(org.organization_id, connection);
              setPending(false);
              setCreated(connection);
              changed();
              void attachedWorkspaces(connection.machine_id, selected).then(
                setWorkspaces,
              );
            }}
          />
        </div>
      )}
    </Dialog>
  );
}
