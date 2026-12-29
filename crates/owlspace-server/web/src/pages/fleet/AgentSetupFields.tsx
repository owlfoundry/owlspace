import { useQuery } from "@tanstack/react-query";
import { useEffect, useId, useState } from "react";
import {
  createProject,
  folderCountLabel,
  machineDirectoriesOptions,
  projectsOptions,
  refreshProjects,
} from "../../api/projects";
import {
  api,
  required,
  scopedSessionProof,
  useScopeGeneration,
  type Schema,
  type SessionProof,
} from "../../api/session";
import { readable } from "../../api/workspace";
import {
  Button,
  Checkbox,
  ErrorState,
  Field,
  Input,
  Option,
  Radio,
  Select,
} from "../../components/ui";
import { useAction } from "../../components/ui/action";
import { useLocale } from "../../i18n/provider";
import type { BindingPath } from "./Runtime";

export type DirectoryMode = Schema<"WorkspaceDirectoryMode">;
type RuntimeOption = Schema<"RuntimeConfigOption">;
type CatalogHarness = Schema<"RuntimeCatalogHarness">;
type Project = Schema<"WorkspaceProject">;
type Inventory = Schema<"MachineProjectDirectories">;
type Directory = Schema<"ProjectDirectory">;

export type ProjectDraft =
  | { kind: "inherit" }
  | { kind: "existing"; id: string; name: string }
  | { kind: "folders"; name: string; roots: readonly Directory[] };

export function runtimeDirectorySupported(harness: string, channel: string) {
  return (
    ["a13n-harness-ui", "antigravity", "codex", "opencode"].includes(harness) ||
    (harness === "claude" && channel === "headless-stream")
  );
}

export function useSetupProjects(path: BindingPath, attached: boolean) {
  const projects = useQuery(projectsOptions(path));
  const inventory = useQuery({
    ...machineDirectoriesOptions(path, path.machine),
    enabled: attached,
    gcTime: 0,
  });
  return {
    projects,
    inventory,
    workspace: readable(projects),
    report: readable(inventory),
  };
}

function orderedRoots(project: Project, report: Inventory) {
  const byId = report.projects.find(
    (entry) => entry.project_id === project.project_id,
  )?.roots;
  return [...project.roots]
    .sort(
      (a, b) =>
        Number(b.root_id === project.primary_root_id) -
        Number(a.root_id === project.primary_root_id),
    )
    .map((root) => {
      const resolution = byId?.find(
        ({ root_id }) => root_id === root.root_id,
      )?.resolution;
      return resolution?.status === "mapped" || resolution?.status === "matched"
        ? resolution.path
        : null;
    });
}

export type ProjectReceipts = Map<string, Promise<Project>>;

export async function resolveSetupProject(
  path: BindingPath,
  draft: ProjectDraft,
  proof: SessionProof,
  receipts: ProjectReceipts,
  definitions: readonly Project[],
  report: Inventory | undefined,
) {
  if (draft.kind === "inherit") return null;
  if (draft.kind === "existing") return draft.id;
  const paths = draft.roots.map(({ path }) => path);
  const key = JSON.stringify(paths);
  const matched =
    report &&
    definitions.find(
      (project) => JSON.stringify(orderedRoots(project, report)) === key,
    );
  if (matched) return matched.project_id;
  let receipt = receipts.get(key);
  if (!receipt) {
    receipt = createProject(
      path,
      {
        name: draft.name,
        machine_id: path.machine,
        roots: draft.roots.map(({ path }, index) => ({
          path,
          primary: index === 0,
        })),
      },
      proof(),
    );
    receipts.set(key, receipt);
  }
  try {
    const project = await receipt;
    proof();
    void refreshProjects(path);
    return project.project_id;
  } catch (error) {
    if (receipts.get(key) === receipt) receipts.delete(key);
    throw error;
  }
}

const isSameRoots = (a: readonly Directory[], b: readonly Directory[]) =>
  a.length === b.length &&
  a.every((root, index) => root.path === b[index]?.path);

export function AgentProjectPicker({
  path,
  attached,
  harness,
  value,
  onChange,
  disabled,
  existingOnly = false,
}: {
  path: BindingPath;
  attached: boolean;
  harness: string;
  value: ProjectDraft | undefined;
  onChange: (_value: ProjectDraft) => void;
  disabled?: boolean;
  existingOnly?: boolean;
}) {
  const { t } = useLocale();
  const id = useId();
  const [search, setSearch] = useState("");
  const [limit, setLimit] = useState(12);
  const { projects, inventory, workspace, report } = useSetupProjects(
    path,
    attached,
  );
  const directories = report?.directories ?? [];
  const suggestions = (report?.suggestions ?? [])
    .filter((group) => group.harness === harness)
    .flatMap((group) => {
      const roots = group.roots.flatMap((index) =>
        directories[index] ? [directories[index]] : [],
      );
      const primary = roots[0];
      return primary && roots.length === group.roots.length
        ? [{ roots, name: group.name ?? primary.name }]
        : [];
    });
  const used = new Set(
    suggestions.flatMap(({ roots }) => roots.map(({ path }) => path)),
  );
  const query = search.trim().toLowerCase();
  const other = directories.filter(({ name, path }) =>
    query ? `${name} ${path}`.toLowerCase().includes(query) : !used.has(path),
  );
  const selectedFolders = value?.kind === "folders" ? value.roots : [];
  const workspaceDefault = workspace?.projects?.find(
    (project) => project.project_id === workspace.default_project_id,
  );
  return (
    <fieldset
      className="agent-setup-section agent-project-picker"
      disabled={disabled}
    >
      <legend>{t("agentSetup.workingProject")}</legend>
      {!existingOnly && suggestions.length > 0 && (
        <section className="agent-setup-group">
          <h4>
            {t("agentSetup.discovered", {
              runtime:
                harness === "a13n-harness-ui" ? "a13n Harness UI" : harness,
            })}
          </h4>
          {suggestions.slice(0, limit).map(({ name, roots }, index) => (
            <label className="agent-setup-choice" key={index}>
              <Radio
                name={id}
                checked={
                  value?.kind === "folders" && isSameRoots(value.roots, roots)
                }
                onChange={() => onChange({ kind: "folders", name, roots })}
              />
              <span>
                <strong>
                  <bdi>{name}</bdi>
                </strong>
                <small>{folderCountLabel(t, roots.length)}</small>
                <span className="agent-setup-roots">
                  {roots.map((root) => (
                    <small key={root.path} className="agent-setup-path">
                      <bdi>{root.path}</bdi>
                    </small>
                  ))}
                </span>
              </span>
            </label>
          ))}
          {suggestions.length > limit && (
            <Button
              size="sm"
              variant="quiet"
              onClick={() => setLimit(limit + 12)}
            >
              {t("agentSetup.showMore")}
            </Button>
          )}
        </section>
      )}
      <section className="agent-setup-group">
        <h4>{t("projectPicker.workspaceProjects")}</h4>
        {(workspace?.projects ?? []).map((project) => {
          const missing =
            report && orderedRoots(project, report).includes(null);
          return (
            <label className="agent-setup-choice" key={project.project_id}>
              <Radio
                name={id}
                checked={
                  value?.kind === "existing" && value.id === project.project_id
                }
                onChange={() =>
                  onChange({
                    kind: "existing",
                    id: project.project_id,
                    name: project.name,
                  })
                }
              />
              <span>
                <strong>
                  <bdi>{project.name}</bdi>
                </strong>
                <small>
                  {missing
                    ? t("agentSetup.unmapped")
                    : folderCountLabel(t, project.roots.length)}
                </small>
              </span>
            </label>
          );
        })}
        {!workspace?.projects?.length && (
          <small className="muted">{t("agentSetup.noProjects")}</small>
        )}
      </section>
      {!existingOnly && (
        <details className="agent-setup-group agent-folders">
          <summary>{t("agentSetup.otherFolders")}</summary>
          <Input
            controlSize="full"
            aria-label={t("agentSetup.searchFolders")}
            placeholder={t("agentSetup.searchFolders")}
            value={search}
            onChange={(event) => {
              setSearch(event.currentTarget.value);
              setLimit(12);
            }}
          />
          {other.slice(0, limit).map((folder) => (
            <label className="agent-setup-choice" key={folder.path}>
              <Checkbox
                checked={selectedFolders.some(
                  (root) => root.path === folder.path,
                )}
                onChange={(event) => {
                  const roots = event.currentTarget.checked
                    ? [...selectedFolders, folder]
                    : selectedFolders.filter(
                        (root) => root.path !== folder.path,
                      );
                  const primary = roots[0];
                  onChange(
                    primary
                      ? {
                          kind: "folders",
                          name:
                            value?.kind === "folders" &&
                            selectedFolders[0]?.path === primary.path
                              ? value.name
                              : primary.name,
                          roots,
                        }
                      : { kind: "inherit" },
                  );
                }}
              />
              <span>
                <strong>
                  <bdi>{folder.name}</bdi>
                </strong>
                <small>
                  <bdi>{folder.path}</bdi>
                </small>
              </span>
            </label>
          ))}
          {other.length > limit && (
            <Button
              size="sm"
              variant="quiet"
              onClick={() => setLimit(limit + 12)}
            >
              {t("agentSetup.showMore")}
            </Button>
          )}
          {!other.length && (
            <small className="muted">
              {t("projectPicker.noMatchingFolders")}
            </small>
          )}
        </details>
      )}
      <label className="agent-setup-choice agent-setup-inherit">
        <Radio
          name={id}
          checked={value?.kind === "inherit"}
          onChange={() => onChange({ kind: "inherit" })}
        />
        <span>
          <strong>{t("agentSetup.inheritProject")}</strong>
          <small>
            {workspaceDefault
              ? t("agentSetup.inheritNamed", { name: workspaceDefault.name })
              : t("agentSetup.inheritEmpty")}
          </small>
        </span>
      </label>
      <ErrorState error={projects.error ?? inventory.error} />
    </fieldset>
  );
}

export function SelectedAgentFolders({
  value,
  onChange,
  disabled,
}: {
  value: Extract<ProjectDraft, { kind: "folders" }>;
  onChange: (_value: ProjectDraft) => void;
  disabled: boolean;
}) {
  const { t } = useLocale();
  return (
    <fieldset className="agent-setup-section" disabled={disabled}>
      <legend>{t("agentSetup.selectedFolders")}</legend>
      <Field label={t("projectPicker.projectName")}>
        <Input
          controlSize="full"
          maxLength={128}
          value={value.name}
          onChange={(event) =>
            onChange({ ...value, name: event.currentTarget.value })
          }
        />
      </Field>
      <ul className="agent-setup-roots agent-setup-selected-roots">
        {value.roots.map(({ path }, index) => (
          <li key={path}>
            <bdi className="agent-setup-path">{path}</bdi>
            {index === 0 && <small>{t("agentSetup.primaryFolder")}</small>}
          </li>
        ))}
      </ul>
    </fieldset>
  );
}

export function AgentDirectoryMode({
  mode,
  onChange,
  disabled,
}: {
  mode: DirectoryMode;
  onChange: (_mode: DirectoryMode) => void;
  disabled?: boolean;
}) {
  const { t } = useLocale();
  const id = useId();
  return (
    <fieldset className="agent-setup-section" disabled={disabled}>
      <legend>{t("agentSetup.directoryMode")}</legend>
      {(["direct", "isolated"] as const).map((item) => (
        <label key={item} className="agent-setup-choice">
          <Radio
            name={id}
            checked={mode === item}
            onChange={() => onChange(item)}
          />
          <span>
            <strong>{t(`agentSetup.mode.${item}`)}</strong>
            <small>{t(`agentSetup.modeHelp.${item}`)}</small>
          </span>
        </label>
      ))}
    </fieldset>
  );
}

export type OptionDraft = {
  model: string;
  reasoning_effort: string;
  acp_config_options: Record<string, string>;
};
export const defaultOptions: OptionDraft = {
  model: "",
  reasoning_effort: "",
  acp_config_options: {},
};
const extraOptions = (harness: string): Record<string, readonly string[]> =>
  harness === "a13n-harness-ui"
    ? {
        fast: ["default", "on", "off", "ultrafast"],
        reasoning_mode: ["default", "standard", "pro"],
      }
    : harness === "antigravity"
      ? { mode: ["plan"] }
      : {};
const modelId = /^[a-z0-9][a-z0-9_.+-]*(?:\/[a-z0-9][a-z0-9_.+-]*)?$/i;
const effortId = /^[a-z0-9][a-z0-9_-]*$/i;

export function validOptions(values: OptionDraft) {
  const model = values.model.trim();
  const effort = values.reasoning_effort.trim();
  return (
    !Array.from(values.model + values.reasoning_effort).some((char) => {
      const code = char.charCodeAt(0);
      return code < 32 || (code >= 127 && code <= 159);
    }) &&
    (!model || (model.length <= 128 && modelId.test(model))) &&
    (!effort || (effort.length <= 32 && effortId.test(effort)))
  );
}

export function preferenceKey(
  account: string,
  path: BindingPath,
  harness: string,
  channel: string,
) {
  return `owlspace.agent-options.v1:${[account, path.org, path.workspace, path.machine, harness, channel].join(":")}`;
}

export function previousOptions(key: string, harness: string): OptionDraft {
  try {
    const raw: unknown = JSON.parse(localStorage.getItem(key) ?? "null");
    if (
      typeof raw !== "object" ||
      !raw ||
      !("model" in raw) ||
      !("reasoning_effort" in raw) ||
      typeof raw.model !== "string" ||
      typeof raw.reasoning_effort !== "string"
    )
      return defaultOptions;
    const extra =
      "acp_config_options" in raw &&
      typeof raw.acp_config_options === "object" &&
      raw.acp_config_options !== null
        ? raw.acp_config_options
        : {};
    const options = {
      model: raw.model,
      reasoning_effort: raw.reasoning_effort,
      acp_config_options: Object.fromEntries(
        Object.entries(extra).filter(
          ([id, value]) =>
            Object.hasOwn(extraOptions(harness), id) &&
            extraOptions(harness)[id]?.includes(value),
        ),
      ),
    };
    return validOptions(options) ? options : defaultOptions;
  } catch {
    return defaultOptions;
  }
}

export function rememberOptions(key: string, value: OptionDraft | null) {
  try {
    if (value) localStorage.setItem(key, JSON.stringify(value));
    else localStorage.removeItem(key);
  } catch {
    /* Preferences are optional. */
  }
}

const catalogApi =
  "/api/browser/organizations/{org}/workspaces/{workspace}/machines/{machine}/runtime-options/{harness}";

export function AgentOptionEditor({
  path,
  harness,
  channel,
  value,
  onChange,
  observed,
  canRefresh,
  canEditExtras,
  disabled,
}: {
  path: BindingPath;
  harness: string;
  channel: string;
  value: OptionDraft;
  onChange: (_value: OptionDraft) => void;
  observed?: readonly RuntimeOption[] | null | undefined;
  canRefresh: boolean;
  canEditExtras: boolean;
  disabled?: boolean;
}) {
  const { t } = useLocale();
  const generation = useScopeGeneration(path);
  const lane =
    harness === "a13n-harness-ui" || harness === "codex" ? harness : undefined;
  const params: BindingPath & { harness: CatalogHarness } = {
    ...path,
    harness: lane ?? "codex",
  };
  const supported =
    !!lane &&
    canRefresh &&
    (!channel || channel === (lane === "codex" ? "app-server" : "acp"));
  const [deadline, setDeadline] = useState<number>();
  const [timedOut, setTimedOut] = useState(false);
  const [refreshAfter, setRefreshAfter] = useState<number>();
  const [busy, setBusy] = useState(false);
  const action = useAction();
  const query = useQuery<Schema<"RuntimeOptionCatalog">>({
    queryKey: ["runtime-preview", params, generation],
    enabled: supported,
    meta: { clearOnAccessLoss: true },
    gcTime: 0,
    retry: 2,
    refetchOnWindowFocus: false,
    refetchOnReconnect: false,
    refetchInterval: ({ state }) =>
      supported &&
      !timedOut &&
      (!deadline || Date.now() < deadline) &&
      state.status !== "error" &&
      state.data?.state === "pending"
        ? 1000
        : false,
    queryFn: async ({ signal }) =>
      required(await api.GET(catalogApi, { params: { path: params }, signal })),
  });
  const cache = supported ? readable(query) : undefined;
  const pending =
    cache?.state === "pending" && !query.isError && !timedOut && !action.error;
  useEffect(() => {
    if (pending && deadline === undefined) setDeadline(Date.now() + 30_000);
    if (!pending || deadline === undefined) return;
    const timer = setTimeout(
      () => setTimedOut(true),
      Math.max(0, deadline - Date.now()),
    );
    return () => clearTimeout(timer);
  }, [pending, deadline]);
  const preview = cache?.state === "ready" ? cache.options : undefined;
  const directory =
    preview && refreshAfter !== undefined && query.dataUpdatedAt > refreshAfter
      ? preview
      : observed?.length
        ? observed
        : (preview ?? []);
  const allowed = extraOptions(harness);
  const extras = directory.filter(
    ({ id, category }) =>
      category !== "model" &&
      category !== "thought_level" &&
      Object.hasOwn(allowed, id),
  );
  const setExtra = (id: string, next: string) => {
    const selections = { ...value.acp_config_options };
    if (next) selections[id] = next;
    else delete selections[id];
    onChange({ ...value, acp_config_options: selections });
  };
  const select = (
    id: string,
    name: string,
    current: string,
    options: readonly Schema<"RuntimeOptionChoice">[],
    change: (_value: string) => void,
  ) => (
    <Field key={id} label={name}>
      <Select controlSize="full" value={current} onValueChange={change}>
        <Option value="">{t("agentSetup.followDefault")}</Option>
        {current && !options.some(({ value }) => value === current) && (
          <Option value={current}>{current}</Option>
        )}
        {options.map(({ name, value }) => (
          <Option key={value} value={value}>
            {name}
          </Option>
        ))}
      </Select>
    </Field>
  );
  const model = directory.find(({ category }) => category === "model");
  const effort = directory.find(({ category }) => category === "thought_level");
  return (
    <fieldset className="agent-setup-section agent-options" disabled={disabled}>
      <legend>{t("agentSetup.runtimeOptions")}</legend>
      <div className="row spread operation-wrap">
        <small className="muted">
          {t(
            directory.length
              ? "agentSetup.availableChoices"
              : "agentSetup.followDefaultHelp",
          )}
        </small>
        {supported && (
          <Button
            size="sm"
            variant="quiet"
            pending={action.pending || pending}
            onClick={() =>
              void action.run(async () => {
                setDeadline(Date.now() + 30_000);
                setTimedOut(false);
                const proof = await scopedSessionProof(path);
                const result = required(
                  await api.POST(catalogApi, {
                    params: { path: params },
                    headers: proof(),
                  }),
                );
                proof();
                setBusy(result.state === "busy");
                if (result.state !== "busy")
                  setRefreshAfter(query.dataUpdatedAt);
                await query.refetch();
              })
            }
          >
            {t("agentSetup.refreshOptions")}
          </Button>
        )}
      </div>
      {(query.isError || (cache?.state === "pending" && timedOut)) && (
        <small role="status" className="muted">
          {t("agentSetup.previewStopped")}
        </small>
      )}
      {(busy || cache?.state === "unavailable") && (
        <small role="status" className="muted">
          {t(busy ? "agentSetup.previewBusy" : "agentSetup.previewUnavailable")}
        </small>
      )}
      {(model || effort || extras.length > 0) && (
        <div className="agent-option-grid">
          {model &&
            select(
              model.id,
              t("runtime.optionalModel"),
              value.model,
              model.options,
              (model) => onChange({ ...value, model }),
            )}
          {effort &&
            select(
              effort.id,
              t("runtime.fieldEffort"),
              value.reasoning_effort,
              effort.options,
              (reasoning_effort) => onChange({ ...value, reasoning_effort }),
            )}
          {canEditExtras &&
            extras.map((option) =>
              select(
                option.id,
                option.name,
                value.acp_config_options[option.id] ?? "",
                option.options.filter(({ value }) =>
                  allowed[option.id]?.includes(value),
                ),
                (next) => setExtra(option.id, next),
              ),
            )}
        </div>
      )}
      <details className="agent-setup-group">
        <summary>{t("agentSetup.manualOptions")}</summary>
        <div className="agent-option-grid">
          <Field label={t("runtime.optionalModel")}>
            <Input
              value={value.model}
              maxLength={128}
              placeholder={t("agentSetup.followDefault")}
              onChange={(event) =>
                onChange({ ...value, model: event.currentTarget.value })
              }
            />
          </Field>
          <Field label={t("runtime.fieldEffort")}>
            <Input
              value={value.reasoning_effort}
              maxLength={32}
              placeholder={t("agentSetup.followDefault")}
              onChange={(event) =>
                onChange({
                  ...value,
                  reasoning_effort: event.currentTarget.value,
                })
              }
            />
          </Field>
          {canEditExtras &&
            Object.entries(allowed)
              .filter(([id]) => !extras.some((option) => option.id === id))
              .map(([id, values]) =>
                select(
                  id,
                  id,
                  value.acp_config_options[id] ?? "",
                  values.map((value) => ({ value, name: value })),
                  (next) => setExtra(id, next),
                ),
              )}
        </div>
      </details>
      {!validOptions(value) && (
        <small role="status">{t("agentSetup.invalidOptions")}</small>
      )}
      <ErrorState error={action.error} />
    </fieldset>
  );
}
