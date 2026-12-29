import { useQuery } from "@tanstack/react-query";
import { useEffect, useRef, useState } from "react";
import {
  api,
  ensureOk,
  scopedSessionProof,
  type SessionProof,
} from "../api/session";
import {
  createProject,
  machineDirectoriesOptions,
  projectMappingRoute,
  projectsOptions,
  refreshProjects,
} from "../api/projects";
import type { Scope } from "../api/workspace-cache";
import { useLocale } from "../i18n/provider";
import { Button, Checkbox, Field, Icon, Input } from "./ui";
import { useAction } from "./ui/action";
import {
  directoryParent,
  matchedProjects,
  projectForDirectory,
  singleRootProject,
  soleDefaultCandidate,
  type Directory,
  type ProjectChoice,
} from "./onboarding-project";

export function OnboardingProjectRow({
  scope,
  machine,
  attached,
  canWrite,
  selected,
  onUse,
  hideWhenEmpty = false,
  visible = true,
}: {
  scope: Scope;
  machine: string;
  attached: boolean;
  canWrite: boolean;
  selected?: ProjectChoice | undefined;
  onUse: (
    _project: ProjectChoice,
    _proof: SessionProof,
  ) => void | Promise<void>;
  hideWhenEmpty?: boolean;
  visible?: boolean;
}) {
  const { t } = useLocale();
  const projects = useQuery(projectsOptions(scope));
  // Exact local paths stay in this authorized Machine query and the mounted row.
  const inventory = useQuery({
    ...machineDirectoriesOptions(scope, machine),
    enabled: attached,
    staleTime: 0,
    gcTime: 0,
  });
  const rereads = useRef(0);
  const report = inventory.isError ? undefined : inventory.data;
  const directories = report?.directories ?? [];
  const workspace = projects.isError ? undefined : projects.data;
  const definitions = workspace?.projects ?? [];
  const defaults = definitions.find(
    (project) => project.project_id === workspace?.default_project_id,
  );
  const [expanded, setExpanded] = useState(false);
  const [search, setSearch] = useState("");
  const [checked, setChecked] = useState(new Set<string>());
  const [created, setCreated] = useState(new Map<string, string>());
  const [failed, setFailed] = useState(new Set<string>());
  const save = useAction();
  const use = useAction();
  const setDefault = useAction();
  const refresh = inventory.refetch;
  const refreshDirectories = (
    <Button
      size="sm"
      variant="quiet"
      disabled={inventory.isFetching || save.pending}
      onClick={() => void refresh()}
    >
      {t(inventory.isError ? "common.retry" : "onboarding.refreshDirectories")}
    </Button>
  );

  useEffect(() => {
    if (
      !visible ||
      !attached ||
      !report ||
      report.directories.length ||
      inventory.isFetching ||
      rereads.current >= 2
    )
      return;
    let timer: ReturnType<typeof setTimeout> | undefined;
    function schedule() {
      clearTimeout(timer);
      if (document.visibilityState !== "visible") return;
      timer = setTimeout(() => {
        rereads.current++;
        void refresh();
      }, 1400);
    }
    schedule();
    document.addEventListener("visibilitychange", schedule);
    return () => {
      clearTimeout(timer);
      document.removeEventListener("visibilitychange", schedule);
    };
  }, [
    visible,
    attached,
    report,
    inventory.isFetching,
    inventory.dataUpdatedAt,
    refresh,
  ]);

  if (!visible || (hideWhenEmpty && !directories.length && !inventory.isError))
    return null;

  const useProject = (project: ProjectChoice, existingProof?: SessionProof) =>
    use.run(async () => {
      const proof = existingProof ?? (await scopedSessionProof(scope));
      proof();
      await onUse(project, proof);
    });
  const clearFolder = (directory: Directory) => {
    setChecked(
      (prior) => new Set([...prior].filter((path) => path !== directory.path)),
    );
    setFailed(
      (prior) => new Set([...prior].filter((path) => path !== directory.path)),
    );
  };
  const markFailed = (directory: Directory) =>
    setFailed((prior) => new Set(prior).add(directory.path));
  const add = (items: Directory[]) =>
    save.run(async () => {
      if (!report || !workspace) return;
      const proof = await scopedSessionProof(scope);
      const known = [...definitions];
      for (const directory of items) {
        const { matched, options } = projectForDirectory(
          directory,
          known,
          report,
        );
        if (matched || options.length) {
          markFailed(directory);
          continue;
        }
        try {
          const project = await createProject(
            scope,
            singleRootProject(machine, directory),
            proof(),
          );
          proof();
          known.push(project);
          setCreated((prior) =>
            new Map(prior).set(directory.path, project.name),
          );
          clearFolder(directory);
          if (items.length === 1) void useProject(project, proof);
        } catch {
          // A failed response can follow a committed create. Refresh the two
          // projections before another attempt, and keep other row receipts.
          proof();
          markFailed(directory);
        }
      }
      await refreshProjects(scope);
    });
  const available = new Map(
    matchedProjects(definitions, report).map((project) => [
      project.project_id,
      { project_id: project.project_id, name: project.name },
    ]),
  );
  if (defaults) available.delete(defaults.project_id);
  const names = new Map<string, number>();
  for (const { name } of directories)
    names.set(name, (names.get(name) ?? 0) + 1);
  const term = search.trim().toLowerCase();
  const filtered = directories.filter(
    ({ name, path }) =>
      !term || `${name} ${directoryParent(path)}`.toLowerCase().includes(term),
  );
  const info = (directory: Directory) =>
    workspace && report
      ? projectForDirectory(directory, definitions, report)
      : { options: [] };
  const eligible = (directory: Directory) => {
    const { matched, options } = info(directory);
    return !!workspace && !matched && !options.length;
  };
  const selectedFolders = directories.filter(
    (directory) => checked.has(directory.path) && eligible(directory),
  );
  const duplicateSelection =
    new Set(selectedFolders.map(({ name }) => name.trim())).size <
    selectedFolders.length;
  const disabled = save.pending || use.pending;
  const only = soleDefaultCandidate(workspace);

  function folder(directory: Directory, single: boolean) {
    const { matched, options } = info(directory);
    const existing = matched;
    const receipt = created.get(directory.path);
    const parent =
      (names.get(directory.name) ?? 0) > 1
        ? directoryParent(directory.path)
        : "";
    const label = (
      <span>
        <bdi>{directory.name}</bdi>
        {parent && (
          <small className="muted">
            {" "}
            · <bdi>{parent}</bdi>
          </small>
        )}
      </span>
    );
    return (
      <div key={directory.path} className="onboarding-directory">
        {!single && !existing && !options.length ? (
          <label className="row">
            <Checkbox
              checked={checked.has(directory.path)}
              disabled={disabled || !canWrite || !eligible(directory)}
              onChange={(event) => {
                const checked = event.currentTarget.checked;
                setChecked((prior) =>
                  checked
                    ? new Set(prior).add(directory.path)
                    : new Set(
                        [...prior].filter((path) => path !== directory.path),
                      ),
                );
              }}
            />
            {label}
          </label>
        ) : (
          <div className="row">
            <Icon name="folder" />
            {label}
          </div>
        )}
        {existing ? (
          <Button
            size="sm"
            variant="quiet"
            disabled={disabled}
            onClick={() => void useProject(existing)}
          >
            {t("onboarding.useProject", { name: existing.name })}
          </Button>
        ) : options.length ? (
          <div className="row operation-wrap">
            {options.map(({ project, root }) => (
              <Button
                key={`${project.project_id}:${root.root_id}`}
                size="sm"
                disabled={disabled || !canWrite}
                onClick={() =>
                  void save.run(async () => {
                    const proof = await scopedSessionProof(scope);
                    try {
                      ensureOk(
                        (
                          await api.PUT(projectMappingRoute, {
                            headers: proof(),
                            params: {
                              path: {
                                ...scope,
                                project: project.project_id,
                                machine,
                              },
                            },
                            body: {
                              roots: [
                                { root_id: root.root_id, path: directory.path },
                              ],
                            },
                          })
                        ).response,
                      );
                      proof();
                      clearFolder(directory);
                    } catch {
                      proof();
                      markFailed(directory);
                    } finally {
                      await refreshProjects(scope);
                    }
                  })
                }
              >
                {t("onboarding.mapProject", {
                  name:
                    project.roots.length === 1
                      ? project.name
                      : `${project.name} · ${root.logical_name}`,
                })}
              </Button>
            ))}
          </div>
        ) : (
          single && (
            <Button
              size="sm"
              disabled={disabled || !canWrite || !eligible(directory)}
              onClick={() => void add([directory])}
            >
              {t("onboarding.addAndUse")}
            </Button>
          )
        )}
        {receipt && !existing && (
          <small className="muted">
            {t("onboarding.projectCreated", { name: receipt })}
          </small>
        )}
        {failed.has(directory.path) && !existing && (
          <small role="status" className="muted">
            {t(
              options.length
                ? "onboarding.projectCollision"
                : "onboarding.projectSaveFailed",
            )}
          </small>
        )}
      </div>
    );
  }

  if (
    !attached &&
    !defaults &&
    !available.size &&
    !(canWrite && only) &&
    !projects.isError
  )
    return null;
  return (
    <section
      className="onboarding-project stack"
      aria-label={t("onboarding.optionalProject")}
    >
      {defaults && (
        <div className="row">
          <Icon name="folder" />
          <span>
            {t("onboarding.inheritWorkspace", { name: defaults.name })}
          </span>
        </div>
      )}
      {(available.size > 0 || (canWrite && only)) && (
        <div className="row operation-wrap">
          {[...available.values()].map((project) => (
            <Button
              key={project.project_id}
              size="sm"
              variant={
                selected?.project_id === project.project_id
                  ? "secondary"
                  : "quiet"
              }
              aria-pressed={selected?.project_id === project.project_id}
              disabled={disabled}
              onClick={() => void useProject(project)}
            >
              {t("onboarding.useProject", { name: project.name })}
            </Button>
          ))}
          {canWrite && only && (
            <Button
              size="sm"
              variant="secondary"
              pending={setDefault.pending}
              disabled={setDefault.pending}
              onClick={() =>
                void setDefault.run(async () => {
                  const proof = await scopedSessionProof(scope);
                  const latest = await projects.refetch();
                  if (
                    latest.isError ||
                    soleDefaultCandidate(latest.data)?.project_id !==
                      only.project_id
                  )
                    throw new Error();
                  ensureOk(
                    (
                      await api.PUT(
                        "/api/browser/organizations/{org}/workspaces/{workspace}/default-project",
                        {
                          params: { path: scope },
                          headers: proof(),
                          body: { default_project_id: only.project_id },
                        },
                      )
                    ).response,
                  );
                  await refreshProjects(scope);
                })
              }
            >
              {t("onboarding.setWorkspaceDefault", { name: only.name })}
            </Button>
          )}
        </div>
      )}
      {!attached ? null : directories.length === 1 && directories[0] ? (
        <>
          {folder(directories[0], true)}
          <div className="row spread operation-wrap">
            <small className="muted">{t("onboarding.projectPrivacy")}</small>
            {refreshDirectories}
          </div>
        </>
      ) : directories.length > 1 ? (
        <>
          <div className="row spread operation-wrap">
            <Button
              size="sm"
              variant="quiet"
              aria-expanded={expanded}
              onClick={() => setExpanded(!expanded)}
              icon={<Icon name="folder" />}
            >
              {t("onboarding.foldersFound", { count: directories.length })}
            </Button>
            {refreshDirectories}
          </div>
          {expanded && (
            <>
              <Field label={t("projectPicker.searchFolders")}>
                <Input
                  controlSize="full"
                  type="search"
                  value={search}
                  onChange={(event) => setSearch(event.currentTarget.value)}
                />
              </Field>
              <div className="onboarding-directory-list stack">
                {filtered.length ? (
                  filtered.map((directory) => folder(directory, false))
                ) : (
                  <small className="muted">
                    {t("projectPicker.noMatchingFolders")}
                  </small>
                )}
              </div>
              <div className="row spread operation-wrap">
                <small className="muted">
                  {t("onboarding.projectPrivacy")}
                </small>
                <Button
                  size="sm"
                  disabled={
                    !canWrite ||
                    disabled ||
                    !selectedFolders.length ||
                    duplicateSelection
                  }
                  onClick={() => void add(selectedFolders)}
                >
                  {t(
                    selectedFolders.length === 0
                      ? "onboarding.addSelectedProjects"
                      : selectedFolders.length === 1
                        ? "onboarding.addProject"
                        : "onboarding.addProjects",
                    {
                      count: selectedFolders.length,
                    },
                  )}
                </Button>
              </div>
              {duplicateSelection && (
                <small role="status" className="muted">
                  {t("onboarding.duplicateProjectSelection")}
                </small>
              )}
            </>
          )}
        </>
      ) : (
        <div className="row operation-wrap">
          <small className="muted" role="status">
            {t(
              inventory.isFetching
                ? "projectPicker.loadingReportedDirectories"
                : inventory.isError
                  ? "onboarding.directoryReadFailed"
                  : "onboarding.noFolders",
            )}
          </small>
          {refreshDirectories}
        </div>
      )}
      {projects.isError && (
        <div>
          <Button
            size="sm"
            variant="quiet"
            onClick={() => void projects.refetch()}
          >
            {t("onboarding.retryProjects")}
          </Button>
        </div>
      )}
      {Boolean(use.error) && (
        <small role="alert" className="muted">
          {t("onboarding.useProjectFailed")}
        </small>
      )}
      {Boolean(setDefault.error) && (
        <small role="alert" className="muted">
          {t("onboarding.defaultFailed")}
        </small>
      )}
    </section>
  );
}
