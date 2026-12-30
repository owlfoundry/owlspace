import { useQuery } from "@tanstack/react-query";
import { Link } from "react-router";
import { workspaceMachineOptions } from "../api/agent-folders";
import { useCapabilities } from "../api/session";
import { readable } from "../api/workspace";
import type { Scope } from "../api/workspace-cache";
import { codeLabel } from "../i18n/labels";
import { useLocale } from "../i18n/provider";
import { workspacePath } from "../routes";

export function isFolderFailure(reason: string) {
  return (
    reason === "folders_unavailable" || reason === "multi_root_unsupported"
  );
}

export function FolderFailure({
  scope,
  reason,
  machine,
  agent,
}: {
  scope: Scope;
  reason: string;
  machine?: string | null | undefined;
  agent?: string | null | undefined;
}) {
  const { t } = useLocale();
  const tenancy = useCapabilities(true).data?.tenancy_mode;
  const machines = useQuery({
    ...workspaceMachineOptions(scope),
    enabled: !!machine && !!agent,
  });
  const owner = readable(machines)?.some(
    (item) =>
      item.machine_id === machine &&
      item.kind === "local_daemon" &&
      item.owned_by_me,
  );
  const base =
    tenancy &&
    workspacePath(
      tenancy,
      { organization_id: scope.org },
      { workspace_id: scope.workspace },
      "agents",
    );
  return (
    <div className="stack">
      <p>{codeLabel(t, reason)}</p>
      {owner && base && machine && agent && (
        <Link
          to={`${base}?${new URLSearchParams({ machine, agent })}#agent-folders`}
        >
          {t("folders.openSettings")}
        </Link>
      )}
    </div>
  );
}
