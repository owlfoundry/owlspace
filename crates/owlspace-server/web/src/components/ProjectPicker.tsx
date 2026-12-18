import { ValidationError } from "../i18n/validation-error.ts";
import { useLocale } from "../i18n/provider";
import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { api, ensureOk, required, type Schema } from "../api/session";
import {
  Button,
  Dialog,
  EmptyState,
  ErrorState,
  Field,
  Input,
  Pill,
  Skeleton,
  Combobox,
  Option,
  Icon,
} from "./ui";
import { field, useAction } from "./ui/action";

export type ProjectScope = { org: string; workspace: string };
export function workspaceMachineOptions(scope: ProjectScope) {
  return {
    queryKey: ["workspace-machines", scope.org, scope.workspace],
    meta: { clearOnAccessLoss: true },
    queryFn: async ({ signal }: { signal: AbortSignal }) =>
      required(
        await api.GET(
          "/api/browser/organizations/{org}/workspaces/{workspace}/machines",
          { params: { path: scope }, signal },
        ),
      ),
  };
}

type Project = Schema<"WorkspaceProject">;
type PickerProps = {
  scope: ProjectScope;
  label: string;
  emptyLabel?: string;
  /** Omit selection to read/change the Workspace default. Other anchors own their selection. */
  selection?: string | null;
  onSelect?: (_project: string | null) => Promise<void>;
  canSelect: boolean;
  canManageProjects: boolean;
};

function MachineDirectory({
  scope,
  machine,
  project,
  canMap,
}: {
  scope: ProjectScope;
  machine: Schema<"MachineRegistration">;
  project: Project | undefined;
  canMap: boolean;
}) {
  const { t } = useLocale();
  const path = { ...scope, machine: machine.machine_id };
  const directories = useQuery({
    queryKey: ["machine-directories", path.org, path.workspace, path.machine],
    queryFn: async ({ signal }) =>
      required(
        await api.GET(
          "/api/browser/organizations/{org}/workspaces/{workspace}/machines/{machine}/project-directories",
          { params: { path }, signal },
        ),
      ),
  });
  const save = useAction();
  const data = directories.data;
  const mapping = data?.mappings.find(
    (entry) => entry.project_id === project?.project_id,
  )?.path;
  const matches =
    project && data
      ? data.directories.filter((dir) =>
          mapping ? dir.path === mapping : dir.name === project.name,
        )
      : [];
  const resolved = matches.length === 1 ? matches[0] : undefined;
  return (
    <li className="operation-card project-machine">
      <div className="row spread operation-wrap">
        <strong>{machine.name}</strong>
        {data && (
          <Pill tone={resolved ? "neutral" : "warning"}>
            {resolved
              ? mapping
                ? t("projectPicker.explicitMapping")
                : t("projectPicker.automaticMatch")
              : t("projectPicker.defaultWorkingDirectory")}
          </Pill>
        )}
      </div>
      {directories.isPending && (
        <Skeleton label={t("projectPicker.loadingReportedDirectories")} />
      )}
      <ErrorState
        error={directories.error}
        again={() => void directories.refetch()}
      />
      {data && (
        <>
          {resolved ? (
            <code className="path-value" dir="ltr">
              {resolved.path}
            </code>
          ) : (
            <p className="muted">
              {mapping
                ? t("projectPicker.theMappedPathIsNoLongerReported")
                : matches.length > 1
                  ? t("projectPicker.moreThanOneDirectoryUsesThisProject")
                  : project
                    ? t("projectPicker.noReportedDirectoryMatchesThisProject")
                    : t("projectPicker.noProjectSelectedForThisPreview")}{" "}
              {t("projectPicker.runsUseTheDefaultWorkingDirectory")}
            </p>
          )}
          {data.directories.length > 0 && (
            <details className="operation-details">
              <summary>
                {t("projectPicker.reportedDirectories")}{" "}
                {data.directories.length}
              </summary>
              <ul className="directory-list">
                {data.directories.map((dir) => (
                  <li key={dir.path}>
                    <span>{dir.name}</span>
                    <code dir="ltr">{dir.path}</code>
                  </li>
                ))}
              </ul>
            </details>
          )}
          {canMap && project && (data.directories.length > 0 || mapping) && (
            <Field
              label={t("project.overrideNamed", { machine: machine.name })}
            >
              <Combobox
                value={mapping ?? ""}
                disabled={save.pending}
                onValueChange={(nextValue) => {
                  const selected = nextValue;
                  void save.run(async () => {
                    ensureOk(
                      (
                        await api.PUT(
                          "/api/browser/organizations/{org}/workspaces/{workspace}/projects/{project}/machines/{machine}",
                          {
                            params: {
                              path: { ...path, project: project.project_id },
                            },
                            body: { path: selected || null },
                          },
                        )
                      ).response,
                    );
                    await directories.refetch();
                  });
                }}
              >
                <Option value="">
                  {t("projectPicker.matchByProjectName")}
                </Option>
                {mapping &&
                  !data.directories.some((dir) => dir.path === mapping) && (
                    <Option value={mapping} disabled>
                      {t("projectPicker.unavailable")} {mapping}
                    </Option>
                  )}
                {data.directories.map((dir) => (
                  <Option
                    key={dir.path}
                    value={dir.path}
                    icon={<Icon name="folder" />}
                  >
                    {dir.name} · {dir.path}
                  </Option>
                ))}
              </Combobox>
            </Field>
          )}
          <ErrorState error={save.error} />
        </>
      )}
    </li>
  );
}

function CreateProject({
  scope,
  close,
  created,
}: {
  scope: ProjectScope;
  close: () => void;
  created: () => void;
}) {
  const { t } = useLocale();
  const action = useAction();
  return (
    <Dialog
      open
      title={t("projectPicker.createWorkspaceProject")}
      close={() => {
        if (!action.pending) close();
      }}
    >
      <form
        className="stack"
        onSubmit={(event) => {
          event.preventDefault();
          const name = field(new FormData(event.currentTarget), "name").trim();
          void action.run(async () => {
            if (!name) throw new ValidationError("validation.projectName");
            required(
              await api.POST(
                "/api/browser/organizations/{org}/workspaces/{workspace}/projects",
                { params: { path: scope }, body: { name } },
              ),
            );
            created();
            close();
          });
        }}
      >
        <Field
          label={t("projectPicker.projectName")}
          hint={t("projectPicker.useTheSameNameAsAMachine")}
        >
          <Input
            name="name"
            maxLength={128}
            disabled={action.pending}
            required
          />
        </Field>
        <ErrorState error={action.error} />
        <Button variant="primary" type="submit" disabled={action.pending}>
          {t("projectPicker.createProject")}
        </Button>
      </form>
    </Dialog>
  );
}

export function ProjectPicker({
  scope,
  label,
  emptyLabel,
  selection,
  onSelect,
  canSelect,
  canManageProjects,
}: PickerProps) {
  const { t } = useLocale();
  const projects = useQuery({
    queryKey: ["workspace-projects", scope.org, scope.workspace],
    queryFn: async ({ signal }) =>
      required(
        await api.GET(
          "/api/browser/organizations/{org}/workspaces/{workspace}/projects",
          { params: { path: scope }, signal },
        ),
      ),
  });
  const machines = useQuery(workspaceMachineOptions(scope));
  const localMachines = machines.data?.filter(
    (machine) => machine.kind === "local_daemon",
  );
  const [create, setCreate] = useState(false);
  const save = useAction();
  const projectId =
    selection !== undefined ? selection : projects.data?.default_project_id;
  const project = projects.data?.projects.find(
    (candidate) => candidate.project_id === projectId,
  );
  return (
    <div className="stack project-picker">
      {projects.isPending ? (
        <Skeleton label={t("projectPicker.loadingWorkspaceProjects")} />
      ) : (
        projects.data && (
          <div className="row operation-wrap project-controls">
            <Field label={label}>
              <Combobox
                value={projectId ?? ""}
                disabled={!canSelect || save.pending}
                onValueChange={(nextValue) => {
                  const id = nextValue || null;
                  void save.run(async () => {
                    if (onSelect) await onSelect(id);
                    else {
                      ensureOk(
                        (
                          await api.PUT(
                            "/api/browser/organizations/{org}/workspaces/{workspace}/default-project",
                            {
                              params: { path: scope },
                              body: { default_project_id: id },
                            },
                          )
                        ).response,
                      );
                      await projects.refetch();
                    }
                  });
                }}
              >
                <Option value="">{emptyLabel ?? t("project.none")}</Option>
                {projectId && !project && (
                  <Option value={projectId} disabled>
                    {t("projectPicker.projectUnavailable")}
                  </Option>
                )}
                {projects.data.projects.map((entry) => (
                  <Option key={entry.project_id} value={entry.project_id}>
                    {entry.name}
                  </Option>
                ))}
              </Combobox>
            </Field>
            {canManageProjects && (
              <Button onClick={() => setCreate(true)}>
                {t("projectPicker.newProject")}
              </Button>
            )}
          </div>
        )
      )}
      <ErrorState
        error={projects.error}
        again={() => void projects.refetch()}
      />
      <ErrorState error={save.error} />
      <div className="project-directory-intro">
        <h3>{t("projectPicker.machineDirectories")}</h3>
        <p className="muted">
          {t("projectPicker.pathsLiveOnTheMachineAddOr")}{" "}
          <code>owlspace project add</code>.
        </p>
      </div>
      {machines.isPending && (
        <Skeleton label={t("projectPicker.loadingAttachedMachines")} />
      )}
      <ErrorState
        error={machines.error}
        again={() => void machines.refetch()}
      />
      {localMachines?.length === 0 && (
        <EmptyState
          variant="section"
          title={t("projectPicker.noLocalMachinesAreAttached")}
        />
      )}
      {!!localMachines?.length && (
        <ul className="operation-list">
          {localMachines.map((machine) => (
            <MachineDirectory
              key={`${machine.machine_id}:${projectId ?? "none"}`}
              scope={scope}
              machine={machine}
              project={project}
              canMap={canManageProjects}
            />
          ))}
        </ul>
      )}
      {create && (
        <CreateProject
          scope={scope}
          close={() => setCreate(false)}
          created={() => void projects.refetch()}
        />
      )}
    </div>
  );
}
