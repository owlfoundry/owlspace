import { useState } from "react";
import { api, required } from "../../api/session";
import { workspaceCapabilities } from "../../api/capabilities";
import {
  Button,
  Checkbox,
  CodeBlock,
  Combobox,
  Dialog,
  ErrorState,
  Field,
  Option,
} from "../../components/ui";
import { useAction } from "../../components/ui/action";
import { OperationForm } from "../../components/ui/Operations";
import { useLocale } from "../../i18n/provider";
import type { WorkspaceProps } from "../Workspace";

export function AddMachine({
  org,
  workspace,
  close,
  refresh,
  machines,
  addAgent,
  reviewAttachment,
}: WorkspaceProps & {
  close: () => void;
  refresh: () => Promise<unknown>;
  machines: readonly { id: string; name: string; attached: boolean }[];
  addAgent?: (_id: string) => void;
  reviewAttachment?: (_id: string) => void;
}) {
  const { t } = useLocale();
  const { workspaceWrite } = workspaceCapabilities(org, workspace);
  const [token, setToken] = useState<string>();
  const [pending, setPending] = useState(false);
  const [exit, setExit] = useState<() => void>();
  const [refreshed, setRefreshed] = useState(false);
  const [selection, setSelection] = useState("");
  const update = useAction();
  const machine = machines.find(({ id }) => id === selection);
  const leave = (next: () => void) => setExit(() => next);
  const requestClose = () => {
    if (token) leave(close);
    else close();
  };
  return (
    <Dialog
      title={t("runtime.addMachine")}
      open
      close={requestClose}
      dismissible={!pending && !update.pending}
      kind="machine-setup"
    >
      {token ? (
        <div className="stack">
          <p>{t("fleet.runOnTargetMachine")}</p>
          <CodeBlock
            code={`owlspace enroll ${location.origin} --profile default`}
          />
          <p>{t("fleet.pasteTheTokenIntoTheHiddenPrompt")}</p>
          <CodeBlock code={token} />
          {refreshed && (
            <>
              <p className="muted" role="status">
                {t("runtime.chooseEnrolledMachine")}
              </p>
              {machines.length > 0 && (
                <Field label={t("runtime.pickMachine")}>
                  <Combobox
                    value={selection}
                    onValueChange={setSelection}
                    disabled={update.pending}
                  >
                    <Option value="">{t("card.choose")}</Option>
                    {machines.map(({ id, name, attached }) => (
                      <Option key={id} value={id}>
                        {name}
                        {attached ? ` · ${t("runtime.workspaceAttached")}` : ""}
                      </Option>
                    ))}
                  </Combobox>
                </Field>
              )}
            </>
          )}
          <ErrorState error={update.error} />
          {exit && (
            <p className="callout" role="alert">
              {t("runtime.tokenCloseWarning")}
            </p>
          )}
          <div className="form-actions">
            {exit ? (
              <>
                <Button onClick={() => setExit(undefined)}>
                  {t("common.cancel")}
                </Button>
                <Button variant="danger" onClick={exit}>
                  {t("common.close")}
                </Button>
              </>
            ) : (
              <>
                <Button
                  pending={update.pending}
                  onClick={() =>
                    void update.run(async () => {
                      await refresh();
                      setRefreshed(true);
                    })
                  }
                >
                  {t("runtime.refreshStatus")}
                </Button>
                {machine && !machine.attached && reviewAttachment && (
                  <Button
                    onClick={() => leave(() => reviewAttachment(machine.id))}
                  >
                    {t("fleet.attachToWorkspace")}
                  </Button>
                )}
                {machine && addAgent && (
                  <Button
                    variant="primary"
                    onClick={() => leave(() => addAgent(machine.id))}
                  >
                    {t("runtime.addAgent")}
                  </Button>
                )}
              </>
            )}
          </div>
        </div>
      ) : (
        <OperationForm
          label={t("runtime.generateToken")}
          onPendingChange={setPending}
          alternative={(locked) => (
            <Button disabled={locked} onClick={close}>
              {t("common.cancel")}
            </Button>
          )}
          onSubmit={async (form) => {
            const result = required(
              await api.POST(
                "/api/browser/organizations/{org}/machine-enrollments",
                {
                  params: { path: { org: org.organization_id } },
                  body: {
                    kind: "local_daemon",
                    workspace_ids:
                      workspaceWrite && form.has("attach")
                        ? [workspace.workspace_id]
                        : [],
                  },
                },
              ),
            );
            setPending(false);
            setToken(result.code);
          }}
        >
          {(locked) => (
            <>
              <p>{t("fleet.runOnTargetMachine")}</p>
              {workspaceWrite && (
                <label className="row scope-choice">
                  <Checkbox name="attach" disabled={locked} />
                  {t("fleet.attachOnEnroll", { workspace: workspace.name })}
                </label>
              )}
            </>
          )}
        </OperationForm>
      )}
    </Dialog>
  );
}
