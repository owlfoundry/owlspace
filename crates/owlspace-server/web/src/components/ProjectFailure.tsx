import { useQuery } from "@tanstack/react-query";
import { Link } from "react-router";
import {
  localMachine,
  machineDirectoriesOptions,
  projectsOptions,
  workspaceMachineOptions,
} from "../api/projects";
import { useCapabilities } from "../api/session";
import type { Scope } from "../api/workspace-cache";
import { codeLabel } from "../i18n/labels";
import { useLocale } from "../i18n/provider";
import { settingsPath } from "../routes";

export function isProjectFailure(reason: string) {
  return (
    reason === "project_roots_unavailable" ||
    reason === "multi_root_unsupported"
  );
}

export function ProjectFailure({
  scope,
  reason,
  project,
  machine,
}: {
  scope: Scope;
  reason: string;
  project?: string | null | undefined;
  machine?: string | undefined;
}) {
  const { t } = useLocale();
  const tenancy = useCapabilities(true).data?.tenancy_mode;
  const projects = useQuery(projectsOptions(scope));
  const failedRoots = reason === "project_roots_unavailable";
  const machines = useQuery({
    ...workspaceMachineOptions(scope),
    enabled: !!machine,
  });
  const visibleMachine =
    !machines.isError &&
    machines.data?.find(
      (item) => item.machine_id === machine && localMachine(item),
    );
  const bindings = useQuery({
    ...machineDirectoriesOptions(
      scope,
      visibleMachine ? visibleMachine.machine_id : "",
    ),
    enabled: !!visibleMachine && failedRoots,
  });
  const definition =
    !projects.isError &&
    projects.data?.projects.find(
      (item) =>
        item.project_id === (project ?? projects.data?.default_project_id),
    );
  const unresolved =
    !bindings.isError &&
    bindings.data?.projects
      .find((item) => item.project_id === (definition && definition.project_id))
      ?.roots.filter(
        ({ resolution }) =>
          resolution.status !== "mapped" && resolution.status !== "matched",
      );
  const unresolvedIds = new Set(
    unresolved ? unresolved.map(({ root_id }) => root_id) : [],
  );
  const missingNames =
    definition && unresolved
      ? definition.roots
          ?.filter(({ root_id }) => unresolvedIds.has(root_id))
          .map(({ logical_name }) => logical_name)
      : undefined;
  const params = new URLSearchParams();
  if (definition) params.set("project", definition.project_id);
  if (visibleMachine) params.set("machine", visibleMachine.machine_id);
  const base =
    tenancy &&
    settingsPath(
      tenancy,
      { organization_id: scope.org },
      { workspace_id: scope.workspace },
      "projects",
    );
  return (
    <div className="project-failure">
      <p>{codeLabel(t, reason)}</p>
      {visibleMachine && !!missingNames?.length && (
        <p>
          {t("projectPicker.unresolvedOnMachine", {
            machine: visibleMachine.name,
            roots: missingNames.join(", "),
          })}
        </p>
      )}
      <p>
        {t(
          failedRoots
            ? "projectPicker.fixFolders"
            : "projectPicker.chooseSupportedAgent",
        )}
      </p>
      {base && failedRoots && (
        <Link to={`${base}${params.size ? `?${params}` : ""}`}>
          {t("projectPicker.openProjects")}
        </Link>
      )}
    </div>
  );
}
