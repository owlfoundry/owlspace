import { useState } from "react";
import { api, type Schema } from "../../api/session";
import { workspaceCapabilities } from "../../api/capabilities";
import {
  Button,
  Checkbox,
  Dialog,
  SegmentedControl,
} from "../../components/ui";
import {
  authorizedData,
  localOnly,
  SecretContent,
  VerifiedForm,
  type AuthModes,
  type Reveal,
} from "../../components/ui/Operations";
import { useLocale } from "../../i18n/provider";
import type { WorkspaceProps } from "../Workspace";
import { ConnectionFields } from "../cloud/ConnectionForms";
import { updateCloudConnection } from "../cloud/Connections";
import { kinds, ProviderIcon, ProviderLabel } from "../cloud/providers";

type Source = "local" | "cloud";
export function AddConnection({
  org,
  workspace,
  initial,
  modes,
  close,
  changed,
  show,
}: WorkspaceProps & {
  initial: Source;
  modes: AuthModes;
  close: () => void;
  changed: () => void;
  show: (_id: string) => void;
}) {
  const { t } = useLocale();
  const authority = workspaceCapabilities(org, workspace);
  const [source, setSource] = useState(initial);
  const [provider, setProvider] =
    useState<Schema<"CloudProviderKind">>("a13n_service");
  const [pending, setPending] = useState(false);
  const [reveal, setReveal] = useState<Reveal>();
  const [created, setCreated] = useState<Schema<"CloudConnection">>();
  const method = authority.organizationWrite ? source : "local";
  return (
    <Dialog
      title={t("runtime.addConnection")}
      open
      close={close}
      dismissible={!pending}
      kind="wide"
    >
      {reveal ? (
        <SecretContent reveal={reveal} close={close} />
      ) : created ? (
        <div className="stack">
          <p role="status">
            {t("runtime.connectionReady", { name: created.name })}
          </p>
          <div className="row">
            <Button onClick={close}>{t("common.done")}</Button>
            <Button variant="primary" onClick={() => show(created.machine_id)}>
              {t("common.details")}
            </Button>
          </div>
        </div>
      ) : (
        <>
          {authority.organizationWrite && (
            <SegmentedControl
              label={t("runtime.source")}
              disabled={pending}
              value={method}
              onChange={setSource}
              options={[
                { value: "local", label: t("runtime.local") },
                { value: "cloud", label: t("runtime.cloud") },
              ]}
            />
          )}
          {method === "local" ? (
            <>
              <p>{t("fleet.enrollNote")}</p>
              <VerifiedForm
                local={localOnly(modes)}
                label={t("fleet.issueToken")}
                onPendingChange={setPending}
                onSubmit={async (form) => {
                  const result = authorizedData(
                    await api.POST(
                      "/api/browser/organizations/{org}/machine-enrollments",
                      {
                        params: { path: { org: org.organization_id } },
                        body: {
                          kind: "local_daemon",
                          workspace_ids:
                            authority.workspaceWrite && form.has("attach")
                              ? [workspace.workspace_id]
                              : [],
                        },
                      },
                    ),
                  );
                  setReveal({
                    label: t("fleet.machineEnrollmentToken"),
                    value: result.code,
                    command: `owlspace enroll ${location.origin} --profile default`,
                    detail: t("fleet.pasteTheTokenIntoTheHiddenPrompt"),
                  });
                  changed();
                }}
              >
                {(locked) =>
                  authority.workspaceWrite && (
                    <label className="row scope-choice">
                      <Checkbox name="attach" disabled={locked} />
                      {t("fleet.attachOnEnroll", { workspace: workspace.name })}
                    </label>
                  )
                }
              </VerifiedForm>
            </>
          ) : (
            <>
              <div
                className="cloud-provider-grid"
                role="group"
                aria-label={t("runtime.source")}
              >
                {kinds.map((kind) => (
                  <button
                    key={kind}
                    type="button"
                    className="cloud-provider-card"
                    aria-pressed={provider === kind}
                    disabled={pending}
                    onClick={() => setProvider(kind)}
                  >
                    <ProviderIcon kind={kind} />{" "}
                    <strong>
                      <ProviderLabel kind={kind} />
                    </strong>
                  </button>
                ))}
              </div>
              <ConnectionFields
                key={provider}
                org={org}
                kind={provider}
                modes={modes}
                workspace={workspace.workspace_id}
                onPendingChange={setPending}
                done={(connection) => {
                  updateCloudConnection(org.organization_id, connection);
                  setCreated(connection);
                  changed();
                }}
              />
            </>
          )}
        </>
      )}
    </Dialog>
  );
}
