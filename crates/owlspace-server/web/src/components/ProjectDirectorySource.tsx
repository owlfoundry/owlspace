import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { Link } from "react-router";
import {
  localMachine,
  machineDirectoriesOptions,
  workspaceMachineOptions,
} from "../api/projects";
import { useCapabilities, type Schema } from "../api/session";
import type { Scope } from "../api/workspace-cache";
import { useLocale } from "../i18n/provider";
import { organizationSettingsPath } from "../routes";
import {
  Combobox,
  EmptyState,
  ErrorState,
  Field,
  Icon,
  Input,
  Option,
  Skeleton,
} from "./ui";

type Directory = Schema<"ProjectDirectory">;

export function ProjectDirectorySource({
  scope,
  machine,
  setMachine,
  selected,
  toggle,
  disabled,
  selectionFull = false,
}: {
  scope: Scope;
  machine: string;
  setMachine: (_id: string) => void;
  selected: ReadonlySet<string>;
  toggle: (_directory: Directory) => void;
  disabled: boolean;
  selectionFull?: boolean;
}) {
  const { t } = useLocale();
  const machines = useQuery(workspaceMachineOptions(scope));
  const tenancy = useCapabilities(true).data?.tenancy_mode;
  const available = machines.isError
    ? undefined
    : machines.data?.filter(localMachine);
  const current = available?.find((entry) => entry.machine_id === machine);
  return (
    <section
      className="stack project-source"
      aria-label={t("projectPicker.reportedFolders")}
    >
      {machines.isPending && (
        <Skeleton label={t("projectPicker.loadingAttachedMachines")} />
      )}
      <ErrorState
        error={machines.error}
        again={() => void machines.refetch()}
      />
      {available &&
        (available.length ? (
          <>
            <Field label={t("projectPicker.sourceMachine")}>
              <Combobox
                controlSize="full"
                value={current?.machine_id ?? ""}
                onValueChange={setMachine}
                disabled={disabled}
              >
                <Option value="" disabled>
                  {t("projectPicker.chooseMachine")}
                </Option>
                {available.map(({ machine_id, name }) => (
                  <Option key={machine_id} value={machine_id}>
                    {name}
                  </Option>
                ))}
              </Combobox>
            </Field>
            {current && (
              <ReportedFolders
                key={machine}
                {...{
                  scope,
                  machine,
                  selected,
                  toggle,
                  disabled,
                  selectionFull,
                }}
              />
            )}
          </>
        ) : (
          <EmptyState
            variant="section"
            title={t("projectPicker.noLocalMachinesAreAttached")}
            detail={t("projectPicker.connectMachineHelp")}
          >
            {tenancy && (
              <Link
                className="button button--secondary"
                to={organizationSettingsPath(
                  tenancy,
                  { organization_id: scope.org },
                  "machines",
                )}
              >
                {t("projectPicker.openMachines")}
              </Link>
            )}
          </EmptyState>
        ))}
    </section>
  );
}

function ReportedFolders({
  scope,
  machine,
  selected,
  toggle,
  disabled,
  selectionFull = false,
}: {
  scope: Scope;
  machine: string;
  selected: ReadonlySet<string>;
  toggle: (_directory: Directory) => void;
  disabled: boolean;
  selectionFull?: boolean;
}) {
  const { t } = useLocale();
  const [search, setSearch] = useState("");
  const query = useQuery(machineDirectoriesOptions(scope, machine));
  const directories = query.isError ? undefined : query.data?.directories;
  const term = search.trim().toLowerCase();
  const matches = directories?.filter(
    ({ name, path }) =>
      name.toLowerCase().includes(term) || path.toLowerCase().includes(term),
  );
  return (
    <>
      {query.isPending && (
        <Skeleton label={t("projectPicker.loadingReportedDirectories")} />
      )}
      <ErrorState error={query.error} again={() => void query.refetch()} />
      {directories &&
        (directories.length ? (
          <>
            <Field label={t("projectPicker.searchFolders")}>
              <Input
                controlSize="full"
                type="search"
                value={search}
                onChange={(event) => setSearch(event.target.value)}
                disabled={disabled}
              />
            </Field>
            {matches?.length ? (
              <ul className="project-folder-list">
                {matches.map((directory) => (
                  <li key={directory.path}>
                    <label className="project-folder-option">
                      <input
                        className="checkbox"
                        type="checkbox"
                        aria-label={`${directory.name} · ${directory.path}`}
                        checked={selected.has(directory.path)}
                        onChange={() => toggle(directory)}
                        disabled={
                          disabled ||
                          (selectionFull && !selected.has(directory.path))
                        }
                      />
                      <Icon name="folder" />
                      <span>
                        <strong>
                          <bdi>{directory.name}</bdi>
                        </strong>
                        <code dir="ltr">{directory.path}</code>
                      </span>
                    </label>
                  </li>
                ))}
              </ul>
            ) : (
              <p className="muted">{t("projectPicker.noMatchingFolders")}</p>
            )}
          </>
        ) : (
          <EmptyState
            variant="section"
            title={t("projectPicker.noFoldersReported")}
          >
            <p>
              {t("projectPicker.addFoldersHelp", {
                command: "owlspace project add <directory>",
                setting: "scan_roots",
              })}
            </p>
            <button
              className="button button--secondary"
              type="button"
              onClick={() => void query.refetch()}
            >
              {t("projectPicker.refreshFolders")}
            </button>
          </EmptyState>
        ))}
    </>
  );
}
