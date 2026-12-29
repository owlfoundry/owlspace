import { inheritedProject } from "./onboarding-project";
import { useLocale } from "../i18n/provider";
import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { api, ensureOk, type Schema } from "../api/session";
import {
  folderCountLabel,
  projectCreation,
  projectsOptions,
  refreshProjects,
  rootAlias,
} from "../api/projects";
import { refreshDiscussions } from "../api/discussions";
import type { Scope } from "../api/workspace-cache";
import { ProjectDirectorySource } from "./ProjectDirectorySource";
import {
  Radio,
  Button,
  Combobox,
  Dialog,
  ErrorState,
  Field,
  Icon,
  Input,
  Option,
  Skeleton,
} from "./ui";
import { isRevisionConflict, useAction } from "./ui/action";

export function ProjectCreation({
  scope,
  close,
  useProject,
}: {
  scope: Scope;
  close: () => void;
  useProject?: (_id: string) => Promise<void>;
}) {
  const { t } = useLocale();
  const action = useAction();
  const [submitProject] = useState(() => projectCreation(scope));
  const [saved, setSaved] = useState<Schema<"WorkspaceProject">>();
  const [machine, setMachine] = useState("");
  const [roots, setRoots] = useState<
    (Schema<"ProjectDirectory"> & { alias: string })[]
  >([]);
  const [customName, setCustomName] = useState<string>();
  const [primary, setPrimary] = useState("");
  const name = customName ?? roots[0]?.name ?? "";
  const primaryPath = roots.some(({ path }) => path === primary)
    ? primary
    : roots[0]?.path;
  return (
    <Dialog
      open
      title={t("projectPicker.newProject")}
      close={close}
      dismissible={!action.pending}
    >
      <form
        className="stack project-form"
        onSubmit={(event) => {
          event.preventDefault();
          void action.run(async () => {
            if (!saved && (!name.trim() || !machine || !roots.length)) return;
            await submitProject(
              {
                name: name.trim(),
                machine_id: machine,
                roots: roots.map(({ path, alias }) => ({
                  path,
                  logical_name: alias,
                  primary: path === primaryPath,
                })),
              },
              setSaved,
              useProject,
            );
            close();
          });
        }}
      >
        {saved ? (
          <p role="status">
            {t("projectPicker.createdNotApplied", { name: saved.name })}
          </p>
        ) : (
          <>
            <ProjectDirectorySource
              scope={scope}
              machine={machine}
              setMachine={(id) => {
                setMachine(id);
                setRoots([]);
                setPrimary("");
              }}
              selected={new Set(roots.map(({ path }) => path))}
              toggle={(directory) =>
                setRoots((previous) =>
                  previous.some(({ path }) => path === directory.path)
                    ? previous.filter(({ path }) => path !== directory.path)
                    : [
                        ...previous,
                        {
                          ...directory,
                          alias: rootAlias(
                            directory.name,
                            previous.map(({ alias }) => alias),
                          ),
                        },
                      ],
                )
              }
              disabled={action.pending}
            />
            {roots.length > 0 && (
              <Field label={t("projectPicker.projectName")}>
                <Input
                  controlSize="full"
                  maxLength={128}
                  value={name}
                  required
                  onChange={(event) => setCustomName(event.target.value)}
                  disabled={action.pending}
                />
              </Field>
            )}
            {roots.length > 1 && (
              <fieldset
                className="project-primary-list"
                disabled={action.pending}
              >
                <legend>{t("projectPicker.primaryFolder")}</legend>
                {roots.map(({ path, alias }) => (
                  <label key={path} className="project-role-row">
                    <Radio
                      name="primary"
                      aria-label={t("projectPicker.primaryNamed", {
                        name: alias,
                      })}
                      checked={path === primaryPath}
                      onChange={() => setPrimary(path)}
                    />
                    <bdi>{alias}</bdi>
                    <span className="muted">
                      {t(
                        path === primaryPath
                          ? "projectPicker.primary"
                          : "projectPicker.additional",
                      )}
                    </span>
                  </label>
                ))}
              </fieldset>
            )}
          </>
        )}
        {saved && isRevisionConflict(action.error) ? (
          <div role="alert" className="error">
            {t("projectPicker.selectionChanged")}
          </div>
        ) : (
          <ErrorState error={action.error} />
        )}
        <div className="row spread operation-wrap">
          {!saved && roots.length > 0 && (
            <small className="muted" aria-live="polite">
              {folderCountLabel(t, roots.length)}
            </small>
          )}
          <Button
            variant="primary"
            type="submit"
            disabled={
              action.pending || (!saved && (!name.trim() || !roots.length))
            }
          >
            {t(
              action.pending
                ? "projectPicker.saving"
                : saved
                  ? "projectPicker.useSavedProject"
                  : useProject
                    ? "projectPicker.createAndUse"
                    : "projectPicker.createProject",
            )}
          </Button>
        </div>
      </form>
    </Dialog>
  );
}

export function ProjectPicker({
  scope,
  label,
  emptyLabel,
  selection,
  boardProject,
  dmInheritance,
  onSelect,
  canSelect,
  canManageProjects,
  allowCreate = true,
}: {
  scope: Scope;
  label: string;
  emptyLabel?: string;
  /** Omit selection to read/change the Workspace default. Other anchors own their selection. */
  selection?: string | null;
  boardProject?: string | null;
  /** Omit for non-DM pickers. A DM override hides the underlying default. */
  dmInheritance?: { source: "agent" | "workspace"; id: string } | null;
  onSelect?: (_project: string | null) => Promise<void>;
  canSelect: boolean;
  canManageProjects: boolean;
  allowCreate?: boolean;
}) {
  const { t } = useLocale();
  const projects = useQuery(projectsOptions(scope));
  const [create, setCreate] = useState(false);
  const save = useAction();
  const projectId =
    selection !== undefined ? selection : projects.data?.default_project_id;
  const project = projects.data?.projects.find(
    (entry) => entry.project_id === projectId,
  );
  const inheritance =
    dmInheritance !== undefined
      ? dmInheritance
      : inheritedProject(
          selection === undefined ? undefined : null,
          boardProject,
          projects.data?.default_project_id,
        );
  const inherited = projects.data?.projects.find(
    (entry) => entry.project_id === inheritance?.id,
  );
  const unsetLabel =
    inherited && inheritance
      ? t(
          inheritance.source === "board"
            ? "onboarding.inheritBoard"
            : inheritance.source === "agent"
              ? "timeline.inheritAgentProject"
              : "onboarding.inheritWorkspace",
          { name: inherited.name },
        )
      : dmInheritance !== undefined
        ? t("timeline.inheritProjectDefaults")
        : (emptyLabel ?? t("project.none"));
  async function select(id: string | null) {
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
      await Promise.all([refreshProjects(scope), refreshDiscussions(scope)]);
    }
  }
  return (
    <div className="stack project-picker">
      {projects.isPending && (
        <Skeleton label={t("projectPicker.loadingWorkspaceProjects")} />
      )}
      {!projects.isError && projects.data && (
        <div className="row operation-wrap project-controls">
          <Field label={label}>
            <Combobox
              value={projectId ?? ""}
              disabled={!canSelect || save.pending}
              onValueChange={(id) => void save.run(() => select(id || null))}
            >
              <Option value="">{unsetLabel}</Option>
              {projectId && !project && (
                <Option value={projectId} disabled>
                  {t("projectPicker.projectUnavailable")}
                </Option>
              )}
              {projects.data.projects.map(({ project_id, name, roots }) => (
                <Option
                  key={project_id}
                  value={project_id}
                  icon={<Icon name="folder" />}
                >
                  {roots && roots.length > 1
                    ? `${name} · ${folderCountLabel(t, roots.length)}`
                    : name}
                </Option>
              ))}
            </Combobox>
          </Field>
          {allowCreate && canManageProjects && canSelect && (
            <Button onClick={() => setCreate(true)} disabled={save.pending}>
              {t("projectPicker.newProject")}
            </Button>
          )}
        </div>
      )}
      <ErrorState
        error={projects.error}
        again={() => void projects.refetch()}
      />
      <ErrorState error={save.error} />
      {create && (
        <ProjectCreation
          scope={scope}
          close={() => setCreate(false)}
          useProject={select}
        />
      )}
    </div>
  );
}
