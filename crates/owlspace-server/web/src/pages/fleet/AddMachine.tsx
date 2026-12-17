import {
  defaultInstallPlatform,
  machineEnrollmentInstructions,
  type InstallPlatform,
} from "../../api/runtime-commands";
import { useState, type ReactNode } from "react";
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
  Pill,
  SegmentedControl,
} from "../../components/ui";
import { useAction } from "../../components/ui/action";
import { OperationForm } from "../../components/ui/Operations";
import { useLocale } from "../../i18n/provider";
import type { WorkspaceProps } from "../Workspace";
import { AddCloudMachine } from "./AddConnection";
import { CopyAgentInstructions } from "./CopyAgentInstructions";

type AddMachineProps = WorkspaceProps & {
  close: () => void;
  refresh: () => Promise<unknown>;
  machinesReady: boolean;
  machines: readonly { id: string; name: string; attached: boolean }[];
  addAgent?: (_id: string) => void;
  reviewAttachment?: (_id: string) => void;
};

type SetupState = { close: () => void; pending: boolean; issued: boolean };

export function AddMachine(
  props: AddMachineProps & { initial: "local" | "cloud" },
) {
  const { t } = useLocale();
  const { organizationWrite, machineEnroll } = workspaceCapabilities(
    props.org,
    props.workspace,
  );
  const [source, setSource] = useState(props.initial);
  const kind = organizationWrite ? source : "local";
  const [cloudLocked, setCloudLocked] = useState(false);
  const render = (content: ReactNode, state: SetupState) => (
    <Dialog
      title={t("runtime.addMachine")}
      open
      close={state.close}
      dismissible={!state.pending}
      kind="machine-setup"
    >
      {organizationWrite && machineEnroll && !state.issued && (
        <SegmentedControl
          label={t("runtime.machineType")}
          value={kind}
          disabled={state.pending}
          onChange={setSource}
          options={[
            { value: "local", label: t("runtime.local") },
            { value: "cloud", label: t("runtime.cloudMachine") },
          ]}
        />
      )}
      {content}
    </Dialog>
  );
  return kind === "cloud" ? (
    render(
      <AddCloudMachine
        {...props}
        changed={() => void props.refresh()}
        onLock={setCloudLocked}
      />,
      { close: props.close, pending: cloudLocked, issued: false },
    )
  ) : (
    <AddLocalMachine {...props} render={render} />
  );
}

function LocalMachineInstructions({
  origin,
  token,
}: {
  origin: string;
  token: string;
}) {
  const { t } = useLocale();
  const [platform, setPlatform] = useState<InstallPlatform>(() =>
    defaultInstallPlatform(navigator.platform),
  );
  const { install, enroll, agentPrompt } = machineEnrollmentInstructions(
    origin,
    token,
    platform,
  );
  return (
    <>
      <p>{t("runtime.enrollAsAgentUser")}</p>
      <section className="machine-terminal">
        <div className="row spread operation-wrap">
          <h3>{t("runtime.terminal")}</h3>
          <SegmentedControl
            label={t("runtime.targetPlatform")}
            value={platform}
            onChange={setPlatform}
            options={[
              { value: "unix", label: t("runtime.platformUnix") },
              { value: "windows", label: t("runtime.platformWindows") },
            ]}
          />
        </div>
        <ol className="machine-terminal-steps">
          <li>
            <div>
              <strong>{t("runtime.installCli")}</strong>
              <span className="muted">{t("runtime.ifNotInstalled")}</span>
            </div>
            <CodeBlock key={platform} code={install} singleLine />
          </li>
          <li>
            <strong>{t("runtime.enrollMachine")}</strong>
            <CodeBlock code={enroll} singleLine />
            <p className="muted">
              {t("runtime.enrollDaemonHint")} <code>owlspace daemon</code>
            </p>
          </li>
        </ol>
      </section>
      <CopyAgentInstructions
        prompt={agentPrompt}
        detail={t("runtime.machineAgentInstructions")}
      />
    </>
  );
}

function AddLocalMachine({
  org,
  workspace,
  close,
  refresh,
  machines,
  machinesReady,
  addAgent,
  reviewAttachment,
  render,
}: AddMachineProps & {
  render: (_content: ReactNode, _state: SetupState) => ReactNode;
}) {
  const { t } = useLocale();
  const { workspaceWrite } = workspaceCapabilities(org, workspace);
  const [token, setToken] = useState<string>();
  const [pending, setPending] = useState(false);
  const [exit, setExit] = useState<() => void>();
  const [refreshed, setRefreshed] = useState(false);
  const [known, setKnown] = useState<ReadonlySet<string>>();
  const [selection, setSelection] = useState("");
  const update = useAction();
  const machine = machines.find(({ id }) => id === selection);
  const leave = (next: () => void) => setExit(() => next);
  const requestClose = () => {
    if (token) leave(close);
    else close();
  };
  return render(
    <>
      {token ? (
        <div className="stack">
          <LocalMachineInstructions origin={location.origin} token={token} />
          {refreshed && machinesReady && (
            <>
              {machines.length === 0 ? (
                <p className="muted" role="status">
                  {t("runtime.noEnrolledMachines")} <code>owlspace doctor</code>
                </p>
              ) : (
                <Field label={t("runtime.pickMachine")}>
                  <Combobox
                    value={selection}
                    onValueChange={setSelection}
                    disabled={update.pending}
                  >
                    <Option value="">{t("runtime.chooseMachineLabel")}</Option>
                    {machines.map(({ id, name, attached }) => (
                      <Option
                        key={id}
                        value={id}
                        description={`${id.slice(0, 8)}${attached ? ` · ${t("runtime.workspaceAttached")}` : ""}`}
                      >
                        {name}
                        {known &&
                          !known.has(id) &&
                          ` · ${t("runtime.newlyDetected")}`}
                      </Option>
                    ))}
                  </Combobox>
                </Field>
              )}
            </>
          )}
          {machine && (
            <div className="row">
              <code>{machine.id.slice(0, 8)}</code>
              {known && !known.has(machine.id) && (
                <Pill>{t("runtime.newlyDetected")}</Pill>
              )}
            </div>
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
            if (machinesReady) setKnown(new Set(machines.map(({ id }) => id)));
            setToken(result.code);
          }}
        >
          {(locked) => (
            <>
              <p>{t("runtime.enrollAsAgentUser")}</p>
              {workspaceWrite && (
                <label className="row scope-choice">
                  <Checkbox name="attach" disabled={locked} defaultChecked />
                  {t("fleet.attachOnEnroll", { workspace: workspace.name })}
                </label>
              )}
            </>
          )}
        </OperationForm>
      )}
    </>,
    {
      close: requestClose,
      pending: pending || update.pending,
      issued: !!token,
    },
  );
}
