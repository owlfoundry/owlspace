import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { useLocation, useSearchParams } from "react-router";
import { workspaceCapabilities } from "../api/capabilities";
import {
  folderCountLabel,
  localMachine,
  machineDirectoriesOptions,
  projectMappingRoute,
  projectRoute,
  projectsOptions,
  refreshProjects,
  rootAlias,
  workspaceMachineOptions,
} from "../api/projects";
import { api, ensureOk, type Schema } from "../api/session";
import type { Scope } from "../api/workspace-cache";
import { ProjectDirectorySource } from "../components/ProjectDirectorySource";
import { ProjectCreation, ProjectPicker } from "../components/ProjectPicker";
import {
  Radio,
  Button,
  Combobox,
  Dialog,
  EmptyState,
  ErrorState,
  Field,
  Input,
  Option,
  Pill,
  SettingsCard,
  Skeleton,
} from "../components/ui";
import { useAction } from "../components/ui/action";
import {
  useNavigationDraft,
  useNavigationLock,
} from "../components/ui/navigation-lock";
import { useLocale, type Key } from "../i18n/provider";
import { WorkspaceHeading, type WorkspaceProps } from "./Workspace";

const MAX_PROJECT_ROOTS = 2048;

type Project = Schema<"WorkspaceProject">;
type Machine = Schema<"MachineRegistration">;
type RootDraft = { key: string; name: string } & (
  { root: string } | { machine: string; path: string }
);

export function Projects({ org, workspace }: WorkspaceProps) {
  const { t } = useLocale();
  const scope = { org: org.organization_id, workspace: workspace.workspace_id };
  const canWrite =
    workspaceCapabilities(org, workspace).workspaceWrite &&
    org.role !== "viewer";
  const query = useQuery(projectsOptions(scope));
  const [search, setSearch] = useSearchParams();
  const { state } = useLocation();
  const projects = query.isError ? undefined : query.data?.projects;
  const project =
    projects?.find((entry) => entry.project_id === search.get("project")) ??
    projects?.[0];
  const [create, setCreate] = useState(false);
  const [edit, setEdit] = useState(false);
  return (
    <div className="settings-stack project-settings">
      <WorkspaceHeading title={t("settings.projects")} />
      {query.isPending && (
        <Skeleton label={t("projectPicker.loadingWorkspaceProjects")} />
      )}
      <ErrorState error={query.error} again={() => void query.refetch()} />
      {projects && (
        <>
          <SettingsCard title={t("fleet.projectDefault")}>
            <ProjectPicker
              scope={scope}
              label={t("fleet.projectDefault")}
              canSelect={canWrite}
              canManageProjects={canWrite}
              allowCreate={false}
            />
          </SettingsCard>
          <SettingsCard
            title={t("projectPicker.workspaceProjects")}
            actions={
              canWrite && (
                <Button onClick={() => setCreate(true)}>
                  {t("projectPicker.newProject")}
                </Button>
              )
            }
          >
            {project ? (
              <>
                <Field label={t("projectPicker.project")}>
                  <Combobox
                    value={project.project_id}
                    onValueChange={(id) =>
                      setSearch({ project: id }, { replace: true, state })
                    }
                  >
                    {projects.map(({ project_id, name, roots }) => (
                      <Option
                        key={project_id}
                        value={project_id}
                      >{`${name} · ${folderCountLabel(t, roots?.length ?? 1)}`}</Option>
                    ))}
                  </Combobox>
                </Field>
                <div className="row spread operation-wrap">
                  <strong>{t("projectPicker.folders")}</strong>
                  {canWrite && project.revision !== undefined && (
                    <Button onClick={() => setEdit(true)}>
                      {t("projectPicker.editProject")}
                    </Button>
                  )}
                </div>
                <ul className="project-definition-list">
                  {project.roots?.map((root) => (
                    <li key={root.root_id} className="project-role-row">
                      <bdi>{root.logical_name}</bdi>
                      <span className="muted">
                        {t(
                          root.root_id === project.primary_root_id
                            ? "projectPicker.primary"
                            : "projectPicker.additional",
                        )}
                      </span>
                    </li>
                  ))}
                </ul>
              </>
            ) : (
              <EmptyState
                variant="section"
                title={t("projectPicker.noProjects")}
              />
            )}
          </SettingsCard>
        </>
      )}
      {project && (
        <ProjectMachines
          key={project.project_id}
          {...{ scope, project, canWrite }}
        />
      )}
      {canWrite && create && (
        <ProjectCreation scope={scope} close={() => setCreate(false)} />
      )}
      {canWrite && edit && project?.revision !== undefined && (
        <EditProject
          key={`edit:${project.project_id}`}
          scope={scope}
          project={{ ...project, revision: project.revision }}
          close={() => setEdit(false)}
        />
      )}
    </div>
  );
}

function EditProject({
  scope,
  project,
  close,
}: {
  scope: Scope;
  project: Project & { revision: number };
  close: () => void;
}) {
  const { t } = useLocale();
  const [revision] = useState(project.revision);
  const [name, setName] = useState(project.name);
  const [roots, setRoots] = useState<RootDraft[]>(() =>
    (project.roots ?? []).map(({ root_id, logical_name }) => ({
      key: root_id,
      root: root_id,
      name: logical_name,
    })),
  );
  const [primary, setPrimary] = useState(project.primary_root_id);
  const [machine, setMachine] = useState("");
  const [adding, setAdding] = useState(false);
  const action = useAction();
  const primaryKey = roots.some(({ key }) => key === primary)
    ? primary
    : roots[0]?.key;
  const names = roots.map((root) => root.name.trim());
  const duplicate = new Set(names).size !== names.length;
  const dirty =
    name !== project.name ||
    primaryKey !== project.primary_root_id ||
    roots.length !== project.roots?.length ||
    roots.some(
      (root, i) =>
        root.key !== project.roots?.[i]?.root_id ||
        root.name !== project.roots?.[i]?.logical_name,
    );
  const changed = revision !== project.revision;
  useNavigationDraft(dirty);
  return (
    <Dialog
      open
      title={t("projectPicker.editProject")}
      close={close}
      dismissible={!action.pending}
    >
      <form
        className="stack project-form"
        onSubmit={(event) => {
          event.preventDefault();
          void action.run(async () => {
            ensureOk(
              (
                await api.PUT(projectRoute, {
                  params: { path: { ...scope, project: project.project_id } },
                  body: {
                    expected_revision: revision,
                    name: name.trim(),
                    roots: roots.map((root) => ({
                      logical_name: root.name.trim(),
                      primary: root.key === primaryKey,
                      ...("root" in root
                        ? { root_id: root.root }
                        : { machine_id: root.machine, path: root.path }),
                    })),
                  },
                })
              ).response,
            );
            await refreshProjects(scope);
            close();
          });
        }}
      >
        <Field label={t("projectPicker.projectName")}>
          <Input
            controlSize="full"
            maxLength={128}
            value={name}
            onChange={(event) => setName(event.target.value)}
            required
            disabled={action.pending}
          />
        </Field>
        <fieldset className="project-primary-list" disabled={action.pending}>
          <legend>{t("projectPicker.folders")}</legend>
          {roots.map((root, i) => (
            <div key={root.key} className="project-edit-root">
              <Input
                aria-label={t("projectPicker.folderName", { number: i + 1 })}
                maxLength={128}
                value={root.name}
                onChange={(event) =>
                  setRoots((previous) =>
                    previous.map((entry) =>
                      entry.key === root.key
                        ? { ...entry, name: event.target.value }
                        : entry,
                    ),
                  )
                }
                required
              />
              {roots.length > 1 && (
                <>
                  <label className="project-role-row">
                    <Radio
                      name="primary"
                      checked={root.key === primaryKey}
                      onChange={() => setPrimary(root.key)}
                      aria-label={t("projectPicker.primaryNamed", {
                        name: root.name,
                      })}
                    />
                    <span className="project-root-role">
                      {t(
                        root.key === primaryKey
                          ? "projectPicker.primary"
                          : "projectPicker.additional",
                      )}
                    </span>
                  </label>
                  <Button
                    variant="quiet"
                    aria-label={t("common.removeNamed", { name: root.name })}
                    onClick={() =>
                      setRoots((previous) =>
                        previous.filter((entry) => entry.key !== root.key),
                      )
                    }
                  >
                    {t("common.remove")}
                  </Button>
                </>
              )}
            </div>
          ))}
        </fieldset>
        <div>
          <Button
            disabled={action.pending}
            aria-expanded={adding}
            onClick={() => setAdding(!adding)}
          >
            {t("projectPicker.addFolders")}
          </Button>
        </div>
        {adding && roots.length >= MAX_PROJECT_ROOTS && (
          <p role="status" className="muted">
            {t("projectPicker.folderLimit", { count: MAX_PROJECT_ROOTS })}
          </p>
        )}
        {adding && (
          <ProjectDirectorySource
            scope={scope}
            machine={machine}
            setMachine={setMachine}
            disabled={action.pending}
            selectionFull={roots.length >= MAX_PROJECT_ROOTS}
            selected={
              new Set(
                roots.flatMap((root) =>
                  "machine" in root && root.machine === machine
                    ? [root.path]
                    : [],
                ),
              )
            }
            toggle={(directory) => {
              const key = JSON.stringify([machine, directory.path]);
              setRoots((previous) =>
                previous.some((entry) => entry.key === key)
                  ? previous.filter(
                      (entry) => entry.key !== key || previous.length === 1,
                    )
                  : previous.length >= MAX_PROJECT_ROOTS
                    ? previous
                    : [
                        ...previous,
                        {
                          key,
                          name: rootAlias(
                            directory.name,
                            previous.map((entry) => entry.name.trim()),
                          ),
                          machine,
                          path: directory.path,
                        },
                      ],
              );
            }}
          />
        )}
        {duplicate && (
          <p role="alert" className="error">
            {t("projectPicker.uniqueFolderNames")}
          </p>
        )}
        {changed && (
          <p role="alert" className="error">
            {t("projectPicker.projectChanged")}
          </p>
        )}
        <ErrorState error={action.error} />
        <Button
          type="submit"
          variant="primary"
          disabled={
            !dirty ||
            changed ||
            action.pending ||
            duplicate ||
            !name.trim() ||
            !roots.length ||
            names.some((value) => !value)
          }
        >
          {t("common.save")}
        </Button>
      </form>
    </Dialog>
  );
}

function ProjectMachines({
  scope,
  project,
  canWrite,
}: {
  scope: Scope;
  project: Project;
  canWrite: boolean;
}) {
  const { t } = useLocale();
  const query = useQuery(workspaceMachineOptions(scope));
  const machines = query.isError ? undefined : query.data?.filter(localMachine);
  const [search, setSearch] = useSearchParams();
  const { state } = useLocation();
  const machine =
    machines?.find(({ machine_id }) => machine_id === search.get("machine")) ??
    machines?.[0];
  return (
    <SettingsCard title={t("projectPicker.machineMappings")}>
      {query.isPending && (
        <Skeleton label={t("projectPicker.loadingAttachedMachines")} />
      )}
      <ErrorState error={query.error} again={() => void query.refetch()} />
      {machines &&
        (machine ? (
          <>
            <Field label={t("projectPicker.sourceMachine")}>
              <Combobox
                value={machine.machine_id}
                onValueChange={(id) =>
                  setSearch(
                    { project: project.project_id, machine: id },
                    { replace: true, state },
                  )
                }
              >
                {machines.map(({ machine_id, name }) => (
                  <Option key={machine_id} value={machine_id}>
                    {name}
                  </Option>
                ))}
              </Combobox>
            </Field>
            <MachineMappings
              key={machine.machine_id}
              {...{ scope, project, canWrite, machine }}
            />
          </>
        ) : (
          <EmptyState
            variant="section"
            title={t("projectPicker.noLocalMachinesAreAttached")}
          />
        ))}
    </SettingsCard>
  );
}

const statusLabels = {
  mapped: "projectPicker.explicitMapping",
  matched: "projectPicker.automaticMatch",
  stale: "projectPicker.statusStale",
  ambiguous: "projectPicker.statusAmbiguous",
  missing: "projectPicker.statusMissing",
  duplicate: "projectPicker.statusDuplicate",
} satisfies Record<Schema<"ProjectRootResolution">["status"], Key>;

function MachineMappings({
  scope,
  project,
  canWrite,
  machine,
}: {
  scope: Scope;
  project: Project;
  canWrite: boolean;
  machine: Machine;
}) {
  const { t } = useLocale();
  const query = useQuery(machineDirectoriesOptions(scope, machine.machine_id));
  const [draft, setDraft] = useState<Record<string, string>>({});
  const action = useAction();
  const data = query.isError ? undefined : query.data;
  const reported = data?.directories ?? [];
  const byPath = new Map(reported.map((entry) => [entry.path, entry]));
  const mappings = new Map(
    data?.mappings.flatMap((entry) =>
      entry.project_id === project.project_id
        ? [[entry.root_id, entry.path] as const]
        : [],
    ),
  );
  const statuses = new Map(
    data?.projects
      .find((entry) => entry.project_id === project.project_id)
      ?.roots.map(({ root_id, resolution }) => [root_id, resolution] as const),
  );
  const changes = Object.entries(draft).filter(
    ([id, path]) => path !== (mappings.get(id) ?? ""),
  );
  useNavigationDraft(canWrite && !!data && changes.length > 0, "machine");
  useNavigationLock(action.pending);
  return (
    <>
      {query.isPending && (
        <Skeleton label={t("projectPicker.loadingReportedDirectories")} />
      )}
      <ErrorState error={query.error} again={() => void query.refetch()} />
      {data && (
        <form
          className="stack project-form"
          onSubmit={(event) => {
            event.preventDefault();
            void action.run(async () => {
              ensureOk(
                (
                  await api.PUT(projectMappingRoute, {
                    params: {
                      path: {
                        ...scope,
                        project: project.project_id,
                        machine: machine.machine_id,
                      },
                    },
                    body: {
                      roots: changes.map(([root_id, path]) => ({
                        root_id,
                        path: path || null,
                      })),
                    },
                  })
                ).response,
              );
              await query.refetch();
              setDraft({});
            });
          }}
        >
          <ul className="project-mapping-list">
            {project.roots?.map(({ root_id, logical_name, match_name }) => {
              const resolution = statuses.get(root_id);
              const status = resolution?.status;
              const explicit = mappings.get(root_id) ?? "";
              const current = draft[root_id] ?? explicit;
              const needsAttention =
                status !== "mapped" && status !== "matched";
              const automatic = {
                value: "",
                label: t("projectPicker.matchByFolderName", {
                  name: match_name,
                }),
              };
              const selected = byPath.get(current);
              const stale =
                current && !selected
                  ? {
                      value: current,
                      label: `${t("projectPicker.unavailable")} ${current}`,
                      disabled: true,
                    }
                  : undefined;
              const asChoice = ({
                path,
                name,
              }: Schema<"ProjectDirectory">) => ({
                value: path,
                label: `${name} · ${path}`,
              });
              return (
                <li key={root_id} className="stack">
                  <div className="row spread operation-wrap">
                    <strong>
                      <bdi>{logical_name}</bdi>
                    </strong>
                    {status && (
                      <Pill tone={needsAttention ? "warning" : "neutral"}>
                        {t(statusLabels[status])}
                      </Pill>
                    )}
                  </div>
                  {resolution && "path" in resolution && (
                    <code className="path-value" dir="ltr">
                      {resolution.path}
                    </code>
                  )}
                  {status === "ambiguous" && (
                    <p className="muted">
                      {t("projectPicker.chooseMatchingFolder")}
                    </p>
                  )}
                  {status === "stale" && (
                    <p className="muted">
                      {t("projectPicker.replaceStaleFolder")}
                    </p>
                  )}
                  {status === "duplicate" && (
                    <p className="muted">
                      {t("projectPicker.chooseDistinctFolder")}
                    </p>
                  )}
                  {status === "missing" && (
                    <p className="muted">
                      {t("projectPicker.reportMissingFolder", {
                        name: match_name,
                      })}
                    </p>
                  )}
                  {canWrite && (reported.length > 0 || explicit) && (
                    <Field
                      label={t("projectPicker.mappingNamed", {
                        name: logical_name,
                      })}
                    >
                      <Combobox
                        value={current}
                        disabled={action.pending}
                        options={[
                          automatic,
                          ...(selected
                            ? [asChoice(selected)]
                            : stale
                              ? [stale]
                              : []),
                        ]}
                        loadOptions={() => {
                          const matches: ReturnType<typeof asChoice>[] = [];
                          const others: ReturnType<typeof asChoice>[] = [];
                          for (const directory of reported) {
                            const group =
                              status === "ambiguous" &&
                              directory.name === match_name
                                ? matches
                                : others;
                            group.push(asChoice(directory));
                          }
                          return [
                            automatic,
                            ...(stale ? [stale] : []),
                            ...matches,
                            ...others,
                          ];
                        }}
                        onValueChange={(path) =>
                          setDraft((previous) => ({
                            ...previous,
                            [root_id]: path,
                          }))
                        }
                      />
                    </Field>
                  )}
                </li>
              );
            })}
          </ul>
          {!!project.roots?.length &&
            project.roots.length === 1 &&
            [...statuses.values()].some(
              (resolution) =>
                resolution.status !== "mapped" &&
                resolution.status !== "matched",
            ) && (
              <p className="muted">
                {t("projectPicker.runsUseTheDefaultWorkingDirectory")}
              </p>
            )}
          <ErrorState error={action.error} />
          {canWrite && changes.length > 0 && (
            <div className="row operation-wrap">
              <Button type="submit" variant="primary" disabled={action.pending}>
                {t("projectPicker.saveMappings")}
              </Button>
              <Button disabled={action.pending} onClick={() => setDraft({})}>
                {t("common.cancel")}
              </Button>
            </div>
          )}
        </form>
      )}
    </>
  );
}
