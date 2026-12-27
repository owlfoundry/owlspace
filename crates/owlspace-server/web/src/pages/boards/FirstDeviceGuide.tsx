import { useState } from "react";
import { useNavigate } from "react-router";
import { Button } from "../../components/ui";
import { useLocale } from "../../i18n/provider";
import { buildPath, refreshRuntime } from "../Fleet";
import type { WorkspaceProps } from "../Workspace";
import { AddMachine } from "../fleet/AddMachine";
import {
  useLocalEnrollment,
  useOrganizationMachines,
} from "../fleet/local-enrollment";

export function FirstDeviceGuide({
  props,
  account,
}: {
  props: WorkspaceProps;
  account: string;
}) {
  const { org, workspace } = props;
  const { t } = useLocale();
  const navigate = useNavigate();
  const key = `owlspace.first-device.dismissed:${account}:${org.organization_id}`;
  const [dismissed, setDismissed] = useState(() => {
    try {
      return localStorage.getItem(key) === "1";
    } catch {
      return false;
    }
  });
  const [open, setOpen] = useState(false);
  const registrations = useOrganizationMachines(
    { org, account },
    !dismissed || open,
  );
  const enrollment = useLocalEnrollment(account, org.organization_id);
  const local = (registrations.data ?? []).filter(
    (machine) => machine.owned_by_me && machine.kind === "local_daemon",
  );
  const machines = local.map((machine) => ({
    id: machine.machine_id,
    name: machine.name,
    attached: machine.workspace_ids.includes(workspace.workspace_id),
    credentialActive: machine.credential_active,
    reported: !!machine.observed_runtime_capabilities,
    runtimes: (machine.observed_runtime_capabilities?.harnesses ?? []).map(
      (entry) => ({
        harness: entry.harness,
        version: entry.version ?? null,
        availableChannels: entry.available_channels,
      }),
    ),
  }));
  const close = () => {
    enrollment.reset();
    setOpen(false);
  };
  return (
    <>
      {!dismissed && registrations.isSuccess && local.length === 0 && (
        <aside className="first-device-guide">
          <header className="row spread">
            <h3>{t("runtime.firstDeviceTitle")}</h3>
            <Button
              variant="quiet"
              size="sm"
              aria-label={t("runtime.dismissFirstDevice")}
              onClick={() => {
                setDismissed(true);
                try {
                  localStorage.setItem(key, "1");
                } catch {
                  /* Hide for this visit. */
                }
              }}
            >
              ×
            </Button>
          </header>
          <p className="muted">{t("runtime.firstDeviceDetail")}</p>
          <div>
            <Button
              size="sm"
              onClick={() => {
                setOpen(true);
                enrollment.start(workspace.workspace_id);
              }}
            >
              {t("runtime.registerDevice")}
            </Button>
          </div>
        </aside>
      )}
      {open && (
        <AddMachine
          {...{ org, workspace, machines, enrollment }}
          initial="local"
          machinesReady={registrations.isSuccess}
          refreshError={registrations.error}
          refresh={() => registrations.refetch({ throwOnError: true })}
          close={close}
          addAgent={(id) => {
            close();
            void refreshRuntime(org.organization_id, workspace.workspace_id);
            void navigate(
              buildPath(props, "agents", { machine: id, add: "1" }),
            );
          }}
          reviewAttachment={(id) => {
            close();
            void navigate(
              buildPath(props, "machines", { machine: id, return: "agents" }),
            );
          }}
        />
      )}
    </>
  );
}
