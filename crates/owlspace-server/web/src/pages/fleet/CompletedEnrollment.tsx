import { useQuery } from "@tanstack/react-query";
import { useCallback, useState, type ReactNode } from "react";
import { workspaceCapabilities } from "../../api/capabilities";
import { attachMachine } from "../../api/cloud";
import { workspaceMachineOptions } from "../../api/projects";
import {
  api,
  ensureOk,
  scopedSessionProof,
  type SessionProof,
} from "../../api/session";
import { readable } from "../../api/workspace";
import {
  Button,
  ErrorState,
  Field,
  Icon,
  Option,
  Select,
} from "../../components/ui";
import { useAction } from "../../components/ui/action";
import { useLocale } from "../../i18n/provider";
import type { WorkspaceProps } from "../Workspace";
import { RegisterAgent } from "./Agents";
import { AutoConnectPicker } from "./AutoConnectPicker";
import { RuntimeLocalGuidance } from "./Runtime";
import { inferWorkspace } from "./auto-connect";
import type { LocalMachineCandidate } from "./onboarding-state";

type Workspace = WorkspaceProps["workspace"];
type DialogState = { close: () => void; locked: boolean };

export function CompletedEnrollment({
  org,
  workspace,
  machine,
  close,
  refresh,
  render,
  openConversation,
  agentManagementHref,
  commands,
  alert,
}: {
  org: WorkspaceProps["org"];
  workspace: Workspace | undefined;
  machine: LocalMachineCandidate;
  close: () => void;
  refresh: () => Promise<unknown>;
  render: (
    _body: ReactNode,
    _footer?: ReactNode,
    _alert?: ReactNode,
    _state?: DialogState,
  ) => ReactNode;
  openConversation?:
    ((_channel: string, _workspace: Workspace) => void) | undefined;
  agentManagementHref?:
    ((_agent: string, _workspace: Workspace) => string) | undefined;
  commands: ReactNode;
  alert?: ReactNode;
}) {
  const { t } = useLocale();
  const writable = org.workspaces.filter(
    (space) => workspaceCapabilities(org, space).workspaceWrite,
  );
  const [chosen, setChosen] = useState<string>();
  const [confirmed, setConfirmed] = useState<string>();
  const [locked, setLocked] = useState(false);
  const [manual, setManual] = useState(false);
  const manualSetup = useAction();
  const target = writable.find(
    (space) =>
      space.workspace_id ===
      (confirmed ??
        chosen ??
        inferWorkspace(
          writable.map((space) => space.workspace_id),
          workspace?.workspace_id,
        )),
  );
  const path = {
    org: org.organization_id,
    workspace: target?.workspace_id ?? "",
    machine: machine.id,
  };
  const listed = !!target && machine.workspaceIds.includes(target.workspace_id);
  // A regular member's org projection omits implicit default-write memberships.
  // Check only the selected Workspace; attach itself is idempotent.
  const attachments = useQuery({
    ...workspaceMachineOptions(path),
    enabled: !!target && org.role === "member" && !listed && !confirmed,
  });
  const attached =
    listed ||
    !!confirmed ||
    readable(attachments)?.some((row) => row.machine_id === machine.id) ===
      true;
  const busy = locked || manualSetup.pending;
  const receiveLock = useCallback((locked: boolean) => setLocked(locked), []);
  async function ensureAttached(proof: SessionProof) {
    if (!target) return;
    if (!attached)
      ensureOk(
        (await api.PUT(attachMachine, { params: { path }, headers: proof() }))
          .response,
      );
    proof();
    // Enable the directory query at the same time as the picker sends the
    // independent Agent requests. Neither waits on a general Fleet refresh.
    setConfirmed(target.workspace_id);
    if (!attached) void refresh();
  }
  if (manual && target)
    return (
      <RegisterAgent
        path={path}
        machine={machine.name}
        workspaceName={target.name}
        observed={machine.observed}
        close={close}
        refresh={() => void refresh()}
        render={(body, footer, error, state) =>
          render(body, footer, error, state)
        }
      />
    );
  return render(
    <div className="stack enrollment-complete">
      <div className="row enrollment-connected" role="status">
        <Icon name="check" />
        <strong>
          {t("onboarding.machineConnected", { name: machine.name })}
        </strong>
      </div>
      {writable.length ? (
        <Field label={t("onboarding.targetWorkspace")}>
          <Select
            controlSize="full"
            value={target?.workspace_id ?? ""}
            disabled={busy || !!confirmed}
            onValueChange={setChosen}
          >
            <Option value="">{t("onboarding.chooseWorkspace")}</Option>
            {writable.map((space) => (
              <Option key={space.workspace_id} value={space.workspace_id}>
                {space.name}
              </Option>
            ))}
          </Select>
        </Field>
      ) : (
        <p className="muted">{t("runtime.machineOrgOnlyNoWriteDetail")}</p>
      )}
      {target && (
        <AutoConnectPicker
          key={target.workspace_id}
          {...{ path, attached, ensureAttached, refresh }}
          owned={machine.credentialActive}
          detected={machine.runtimes ?? []}
          onConversation={
            openConversation
              ? (channel) => openConversation(channel, target)
              : undefined
          }
          agentManagementHref={
            agentManagementHref
              ? (agent) => agentManagementHref(agent, target)
              : undefined
          }
          onLock={receiveLock}
          secondary={
            <details className="onboarding-manual">
              <summary>{t("onboarding.manualTerminal")}</summary>
              <Button
                size="sm"
                disabled={busy}
                onClick={() =>
                  void manualSetup.run(async () => {
                    await ensureAttached(await scopedSessionProof(path));
                    setManual(true);
                  })
                }
              >
                {t("onboarding.openTerminalSetup")}
              </Button>
              {!machine.runtimes?.length && (
                <RuntimeLocalGuidance mode="discover" />
              )}
              <ErrorState error={manualSetup.error} />
            </details>
          }
        />
      )}
      <details className="onboarding-manual enrollment-commands">
        <summary>{t("onboarding.showEnrollmentCommands")}</summary>
        {commands}
      </details>
    </div>,
    <Button disabled={busy} onClick={close}>
      {t("common.done")}
    </Button>,
    alert,
    { close, locked: busy },
  );
}
