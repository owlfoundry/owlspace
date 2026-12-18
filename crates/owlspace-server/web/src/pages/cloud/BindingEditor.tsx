import { useLocale } from "../../i18n/provider";
import { useId, useState, type ReactNode } from "react";
import { replaceEqualDeep } from "@tanstack/react-query";
import { useNavigationDraft } from "../../components/ui/navigation-lock";
import { a13nEnvironment, bindingRequest, cloudWork } from "../../api/cloud";
import { api, type Schema } from "../../api/session";
import {
  Button,
  Combobox,
  Field,
  Input,
  MultiSelect,
  Option,
  Pill,
  Select,
  SettingRow,
  Textarea,
  ToggleSwitch,
} from "../../components/ui";
import { authorizedData, OperationForm } from "../../components/ui/Operations";

export type BindingPath = { org: string; workspace: string; agent_id: string };
type Binding = Schema<"CloudAgentBinding">;
type Catalog = Schema<"CloudProviderCatalog">;
type Resource = { id: string; name?: string | null };
type A13nBinding = Extract<Binding, { provider_kind: "a13n_service" }>;
type ClaudeBinding = Extract<Binding, { provider_kind: "anthropic_managed" }>;
type OpenAiBinding = Extract<Binding, { provider_kind: "openai_agents" }>;

const options = (resources: readonly Resource[]) =>
  resources.map((item) => ({ value: item.id, label: item.name || item.id }));
const missing = (id: string, resources: readonly Resource[]) =>
  id !== "" && !resources.some((item) => item.id === id);

function BindingDisclosure({
  label,
  children,
}: {
  label: string;
  children: ReactNode;
}) {
  const [open, setOpen] = useState(false);
  const id = useId();
  return (
    <div className="cloud-advanced">
      <Button
        variant="quiet"
        aria-expanded={open}
        aria-controls={id}
        onClick={() => setOpen(!open)}
      >
        {label}
      </Button>
      <div className="cloud-advanced-body" id={id} hidden={!open}>
        {children}
      </div>
    </div>
  );
}

function Choice({
  label,
  value,
  change,
  resources,
  disabled,
  optional,
}: {
  label: string;
  value: string;
  change: (_value: string) => void;
  resources: readonly Resource[];
  disabled: boolean;
  optional?: boolean;
}) {
  const { t } = useLocale();
  const stale = missing(value, resources);
  return (
    <Field
      label={label}
      hint={
        stale ? (
          <span className="cloud-missing">
            {t("cloud.noCatalogId")} <bdi>{value}</bdi>
          </span>
        ) : undefined
      }
    >
      <Combobox
        controlSize="full"
        disabled={disabled}
        required={!optional}
        value={value}
        onValueChange={change}
        placeholder={t("cloud.noResource")}
        options={[
          ...(optional
            ? [{ value: "", label: t("cloud.providerDefault") }]
            : []),
          ...(stale ? [{ value, label: value }] : []),
          ...options(resources),
        ]}
      />
    </Field>
  );
}
function MultiChoice({
  label,
  values,
  change,
  resources,
  disabled,
}: {
  label: string;
  values: readonly string[];
  change: (_values: string[]) => void;
  resources: readonly Resource[];
  disabled: boolean;
}) {
  const { t } = useLocale();
  const stale = values.filter((id) => missing(id, resources));
  return (
    <Field
      label={label}
      hint={
        stale.length ? (
          <span className="cloud-missing">
            {t("cloud.noCatalogId")} <bdi>{stale.join(", ")}</bdi>
          </span>
        ) : undefined
      }
    >
      <MultiSelect
        values={values}
        onValuesChange={change}
        disabled={disabled}
        options={[
          ...stale.map((id) => ({ value: id, label: id })),
          ...options(resources),
        ]}
      />
    </Field>
  );
}

function Rows<T>({
  items,
  change,
  empty,
  title,
  children,
  disabled,
}: {
  items: T[];
  change: (_rows: T[]) => void;
  empty: () => T;
  title: string;
  children: (_item: T, _set: (_updated: T) => void) => ReactNode;
  disabled: boolean;
}) {
  const { t } = useLocale();
  return (
    <div className="stack cloud-rows">
      <strong>{title}</strong>
      {items.map((item, index) => (
        <div className="stack cloud-field-row" key={index}>
          {children(item, (updated) =>
            change(
              items.map((candidate, i) => (i === index ? updated : candidate)),
            ),
          )}
          <Button
            size="sm"
            variant="quiet-danger"
            disabled={disabled}
            onClick={() => change(items.filter((_, i) => i !== index))}
          >
            {t("common.remove")}
          </Button>
        </div>
      ))}
      <Button
        size="sm"
        disabled={disabled}
        onClick={() => change([...items, empty()])}
      >
        {t("common.add")}
      </Button>
    </div>
  );
}
const environmentModes = {
  agent_default: "cloud.modeDefault",
  thread_instance: "cloud.modeThread",
  run_existing: "cloud.modeExisting",
  run_fresh: "cloud.modeFresh",
  run_none: "cloud.modeNone",
} as const satisfies Record<Schema<"A13nEnvironmentSelection">["mode"], string>;

function A13nFields({
  binding,
  catalog,
  set,
  disabled,
}: {
  binding: A13nBinding;
  catalog: Extract<Catalog, { provider_kind: "a13n_service" }>;
  set: (_binding: A13nBinding) => void;
  disabled: boolean;
}) {
  const { t } = useLocale();
  const e = binding.environment;
  const revisions =
    catalog.agents.find((agent) => agent.id === binding.remote_agent_id)
      ?.revisions ?? [];
  const browsers = binding.browser_ids ?? [];
  return (
    <>
      <Choice
        label={t("cloud.revision")}
        value={binding.revision_id ?? ""}
        change={(value) => set({ ...binding, revision_id: value || null })}
        resources={revisions}
        disabled={disabled}
        optional
      />
      <Field label={t("cloud.environmentMode")}>
        <Select
          controlSize="full"
          value={e.mode}
          disabled={disabled}
          onValueChange={(value) => {
            if (Object.hasOwn(environmentModes, value))
              set({
                ...binding,
                environment: a13nEnvironment(
                  value as keyof typeof environmentModes,
                  "",
                ),
              });
          }}
        >
          {Object.entries(environmentModes).map(([value, label]) => (
            <Option key={value} value={value}>
              {t(label)}
            </Option>
          ))}
        </Select>
      </Field>
      {(e.mode === "thread_instance" ||
        e.mode === "run_existing" ||
        e.mode === "run_fresh") && (
        <Choice
          label={
            e.mode === "run_fresh"
              ? t("cloud.template")
              : t("cloud.environment")
          }
          value={e.mode === "run_fresh" ? e.template_id : e.environment_id}
          change={(id) =>
            set({ ...binding, environment: a13nEnvironment(e.mode, id) })
          }
          resources={
            e.mode === "run_fresh"
              ? catalog.environment_templates
              : catalog.environments
          }
          disabled={disabled}
        />
      )}
      <BindingDisclosure label={t("common.advanced")}>
        <div className="stack">
          <Rows
            title={t("cloud.mounts")}
            items={binding.extra_environment_mounts ?? []}
            change={(items) =>
              set({ ...binding, extra_environment_mounts: items })
            }
            empty={(): Schema<"A13nEnvironmentMount"> => ({
              name: "",
              environment_id: "",
            })}
            disabled={disabled}
          >
            {(item, change) => (
              <>
                <Field label={t("cloud.mountName")}>
                  <Input
                    value={item.name}
                    onChange={(event) =>
                      change({ ...item, name: event.currentTarget.value })
                    }
                    required
                  />
                </Field>
                <Choice
                  label={t("cloud.environment")}
                  value={item.environment_id}
                  change={(value) => change({ ...item, environment_id: value })}
                  resources={catalog.environments}
                  disabled={disabled}
                />
                <Field label={t("common.directory")}>
                  <Input
                    value={item.working_directory ?? ""}
                    onChange={(event) =>
                      change({
                        ...item,
                        working_directory: event.currentTarget.value || null,
                      })
                    }
                  />
                </Field>
              </>
            )}
          </Rows>
          <MultiChoice
            label={t("cloud.browserOrder")}
            values={browsers}
            change={(ids) => set({ ...binding, browser_ids: ids })}
            resources={catalog.browsers}
            disabled={disabled}
          />
          {!!browsers.length && (
            <ol className="operation-list">
              {browsers.map((id, index) => (
                <li key={id} className="row spread">
                  <bdi>
                    {catalog.browsers.find((item) => item.id === id)?.name ||
                      id}
                  </bdi>
                  <Button
                    size="sm"
                    disabled={disabled || !index}
                    onClick={() => {
                      const sorted = [...browsers];
                      const previous = sorted[index - 1];
                      if (previous !== undefined)
                        sorted.splice(index - 1, 2, id, previous);
                      set({ ...binding, browser_ids: sorted });
                    }}
                  >
                    {t("bindingEditor.moveUp")}
                  </Button>
                </li>
              ))}
            </ol>
          )}
          <Rows
            title={t("cloud.memoryMounts")}
            items={binding.memory_mounts ?? []}
            change={(items) => set({ ...binding, memory_mounts: items })}
            empty={() => ({ name: "", memory_id: "", access: "read" as const })}
            disabled={disabled}
          >
            {(item, change) => (
              <>
                <Field label={t("cloud.mountName")}>
                  <Input
                    value={item.name}
                    onChange={(event) =>
                      change({ ...item, name: event.currentTarget.value })
                    }
                    required
                  />
                </Field>
                <Choice
                  label={t("cloud.memory")}
                  value={item.memory_id}
                  change={(value) => change({ ...item, memory_id: value })}
                  resources={catalog.memories}
                  disabled={disabled}
                />
                <Field label={t("cloud.access")}>
                  <Select
                    disabled={disabled}
                    value={item.access}
                    onValueChange={(value) =>
                      change({
                        ...item,
                        access: value === "write" ? "write" : "read",
                      })
                    }
                  >
                    <Option value="read">{t("common.read")}</Option>
                    <Option value="write">{t("common.write")}</Option>
                  </Select>
                </Field>
                <Field label={t("cloud.recall")}>
                  <ToggleSwitch
                    checked={!!item.recall}
                    onChange={(event) =>
                      change({ ...item, recall: event.currentTarget.checked })
                    }
                  />
                </Field>
              </>
            )}
          </Rows>
        </div>
      </BindingDisclosure>
    </>
  );
}

type ClaudeResource = Schema<"AnthropicSessionResource">;
const blankResource = (kind: string): ClaudeResource =>
  kind === "file"
    ? { type: "file", file_id: "" }
    : kind === "memory_store"
      ? { type: "memory_store", memory_store_id: "" }
      : { type: "github_repository", url: "" };
function ClaudeFields({
  binding,
  catalog,
  set,
  disabled,
}: {
  binding: ClaudeBinding;
  catalog: Extract<Catalog, { provider_kind: "anthropic_managed" }>;
  set: (_binding: ClaudeBinding) => void;
  disabled: boolean;
}) {
  const { t } = useLocale();
  const env = catalog.environments.find(
    (item) => item.id === binding.environment_id,
  );
  const versions =
    catalog.agents.find((agent) => agent.id === binding.remote_agent_id)
      ?.versions ?? [];
  return (
    <>
      <Field
        label={t("cloud.agentVersion")}
        hint={
          binding.version != null && !versions.includes(binding.version) ? (
            <span className="cloud-missing">{t("cloud.missingVersion")}</span>
          ) : undefined
        }
      >
        <Input
          type="number"
          min="1"
          step="1"
          value={binding.version ?? ""}
          onChange={(event) =>
            set({
              ...binding,
              version: event.currentTarget.value
                ? event.currentTarget.valueAsNumber
                : null,
            })
          }
        />
      </Field>
      <Choice
        label={t("cloud.environment")}
        value={binding.environment_id}
        change={(id) => set({ ...binding, environment_id: id })}
        resources={catalog.environments}
        disabled={disabled}
      />
      {env && (
        <div className="row cloud-row">
          <Pill>
            {env.kind === "cloud"
              ? t("bindingEditor.cloud")
              : t("cloud.selfHosted")}
          </Pill>
          {env.networking && (
            <>
              <Pill>
                {env.networking.mode} {t("bindingEditor.network")}
              </Pill>
              <Pill>
                {env.networking.allowed_hosts.length}{" "}
                {t("bindingEditor.allowedHosts")}
              </Pill>
              {env.networking.allow_package_managers != null && (
                <Pill>
                  {env.networking.allow_package_managers
                    ? t("bindingEditor.packageManagersAllowed")
                    : t("bindingEditor.packageManagersBlocked")}
                </Pill>
              )}
            </>
          )}
          {env.packages && (
            <Pill>
              {env.packages.apt.length} APT · {env.packages.npm.length} npm ·{" "}
              {env.packages.pip.length} pip
            </Pill>
          )}
        </div>
      )}
      <MultiChoice
        label={t("cloud.vaults")}
        values={binding.vault_ids ?? []}
        change={(ids) => set({ ...binding, vault_ids: ids })}
        resources={catalog.vaults}
        disabled={disabled}
      />
      <BindingDisclosure label={t("cloud.sessionResources")}>
        <div className="stack">
          <Rows
            title={t("cloud.resources")}
            items={binding.resources ?? []}
            change={(items) => set({ ...binding, resources: items })}
            empty={() => blankResource("github_repository")}
            disabled={disabled}
          >
            {(item, change) => (
              <>
                <Field label={t("cloud.resourceType")}>
                  <Select
                    value={item.type}
                    onValueChange={(value) => change(blankResource(value))}
                    disabled={disabled}
                  >
                    <Option value="github_repository">
                      {t("cloud.repository")}
                    </Option>
                    <Option value="file">{t("common.file")}</Option>
                    <Option value="memory_store">{t("cloud.memory")}</Option>
                  </Select>
                </Field>
                {item.type === "github_repository" && (
                  <>
                    <Field label={t("cloud.repositoryUrl")}>
                      <Input
                        type="url"
                        value={item.url}
                        onChange={(event) =>
                          change({ ...item, url: event.currentTarget.value })
                        }
                        required
                      />
                    </Field>
                    <Field label={t("common.reference")}>
                      <Input
                        value={item.reference ?? ""}
                        onChange={(event) =>
                          change({
                            ...item,
                            reference: event.currentTarget.value || null,
                          })
                        }
                      />
                    </Field>
                  </>
                )}
                {item.type === "file" && (
                  <Field label={t("cloud.fileId")}>
                    <Input
                      value={item.file_id}
                      onChange={(event) =>
                        change({ ...item, file_id: event.currentTarget.value })
                      }
                      required
                    />
                  </Field>
                )}
                {item.type !== "memory_store" ? (
                  <Field label={t("cloud.mountPath")}>
                    <Input
                      value={item.mount_path ?? ""}
                      onChange={(event) =>
                        change({
                          ...item,
                          mount_path: event.currentTarget.value || null,
                        })
                      }
                    />
                  </Field>
                ) : (
                  <>
                    <Field label={t("cloud.memoryId")}>
                      <Input
                        value={item.memory_store_id}
                        onChange={(event) =>
                          change({
                            ...item,
                            memory_store_id: event.currentTarget.value,
                          })
                        }
                        required
                      />
                    </Field>
                    <Field label={t("cloud.access")}>
                      <Select
                        disabled={disabled}
                        value={item.access ?? ""}
                        onValueChange={(value) =>
                          change({
                            ...item,
                            access:
                              value === "read_only" || value === "read_write"
                                ? value
                                : null,
                          })
                        }
                      >
                        <Option value="">{t("cloud.providerDefault")}</Option>
                        <Option value="read_only">
                          {t("common.readOnly")}
                        </Option>
                        <Option value="read_write">{t("oauth.write")}</Option>
                      </Select>
                    </Field>
                    <Field label={t("cloud.instructions")}>
                      <Textarea
                        value={item.instructions ?? ""}
                        onChange={(event) =>
                          change({
                            ...item,
                            instructions: event.currentTarget.value || null,
                          })
                        }
                      />
                    </Field>
                  </>
                )}
              </>
            )}
          </Rows>
        </div>
      </BindingDisclosure>
    </>
  );
}

function OpenAiFields({
  binding,
  catalog,
  set,
  disabled,
}: {
  binding: OpenAiBinding;
  catalog: Extract<Catalog, { provider_kind: "openai_agents" }>;
  set: (_binding: OpenAiBinding) => void;
  disabled: boolean;
}) {
  const { t } = useLocale();
  const environment = binding.environment;
  return (
    <>
      <Field label={t("cloud.environment")}>
        <Select
          disabled={disabled}
          value={environment?.type ?? ""}
          onValueChange={(value) =>
            set({
              ...binding,
              environment:
                value === "template"
                  ? { type: value, environment_template_id: "" }
                  : value === "self_hosted"
                    ? { type: value, workspace_directory: "" }
                    : null,
            })
          }
        >
          <Option value="">{t("cloud.providerDefault")}</Option>
          <Option value="template">{t("cloud.templateOption")}</Option>
          <Option value="self_hosted">{t("cloud.selfHosted")}</Option>
        </Select>
      </Field>
      {environment?.type === "template" && (
        <>
          <Choice
            label={t("cloud.template")}
            value={environment.environment_template_id}
            change={(value) =>
              set({
                ...binding,
                environment: { ...environment, environment_template_id: value },
              })
            }
            resources={catalog.environment_templates}
            disabled={disabled}
          />
          <Field label={t("cloud.containerSize")}>
            <Select
              disabled={disabled}
              value={environment.override?.container_size ?? ""}
              onValueChange={(value) =>
                set({
                  ...binding,
                  environment: {
                    ...environment,
                    override: {
                      ...environment.override,
                      container_size:
                        value === "small" ||
                        value === "medium" ||
                        value === "large"
                          ? value
                          : null,
                    },
                  },
                })
              }
            >
              <Option value="">{t("cloud.templateDefault")}</Option>
              <Option value="small">{t("cloud.containerSmall")}</Option>
              <Option value="medium">{t("cloud.containerMedium")}</Option>
              <Option value="large">{t("cloud.containerLarge")}</Option>
            </Select>
          </Field>
          <Field label={t("cloud.desktop")}>
            <Select
              disabled={disabled}
              value={String(environment.override?.desktop_enabled ?? "")}
              onValueChange={(value) =>
                set({
                  ...binding,
                  environment: {
                    ...environment,
                    override: {
                      ...environment.override,
                      desktop_enabled: value === "" ? null : value === "true",
                    },
                  },
                })
              }
            >
              <Option value="">{t("cloud.templateDefault")}</Option>
              <Option value="true">{t("common.yes")}</Option>
              <Option value="false">{t("common.no")}</Option>
            </Select>
          </Field>
        </>
      )}
      {environment?.type === "self_hosted" && (
        <>
          <Field label={t("cloud.workspaceDirectory")}>
            <Input
              value={environment.workspace_directory}
              onChange={(event) =>
                set({
                  ...binding,
                  environment: {
                    ...environment,
                    workspace_directory: event.currentTarget.value,
                  },
                })
              }
              required
            />
          </Field>
          <Field
            label={t("cloud.capabilityDirectories")}
            hint={t("cloud.pathHint")}
          >
            <Textarea
              defaultValue={
                environment.capability_directories?.join("\n") ?? ""
              }
              onChange={(event) =>
                set({
                  ...binding,
                  environment: {
                    ...environment,
                    capability_directories: event.currentTarget.value
                      .split("\n")
                      .map((line) => line.trim())
                      .filter(Boolean),
                  },
                })
              }
            />
          </Field>
        </>
      )}
      <MultiChoice
        label={t("cloud.vaults")}
        values={binding.vault_ids ?? []}
        change={(ids) => set({ ...binding, vault_ids: ids })}
        resources={catalog.vaults}
        disabled={disabled}
      />
    </>
  );
}

function blankBinding(kind: Binding["provider_kind"]): Binding {
  switch (kind) {
    case "a13n_service":
      return {
        provider_kind: kind,
        remote_agent_id: "",
        environment: { mode: "agent_default" },
      };
    case "anthropic_managed":
      return { provider_kind: kind, remote_agent_id: "", environment_id: "" };
    case "openai_agents":
      return { provider_kind: kind, remote_agent_id: "" };
  }
}

export function useBindingDraft(
  initialBinding: Binding,
  initialApprove: boolean,
  editable: boolean,
) {
  const [binding, set] = useState(initialBinding);
  const [approve, setApprove] = useState(initialApprove);
  const [saved, setSaved] = useState(() => ({ binding, approve }));
  useNavigationDraft(
    editable && replaceEqualDeep(saved, { binding, approve }) !== saved,
    "machine",
  );
  return {
    binding,
    set,
    approve,
    setApprove,
    markSaved: () => setSaved({ binding, approve }),
  };
}

export function BindingEditor({
  path,
  catalog,
  current,
  initialCandidate,

  editable,
  done,
  pendingChange,
}: {
  path: BindingPath;
  catalog: Catalog;
  current?: Schema<"CloudBinding">;
  initialCandidate?: string;

  editable: boolean;
  done: (_binding: Schema<"CloudBinding">) => void;
  pendingChange: (_pending: boolean) => void;
}) {
  const { t } = useLocale();
  const { binding, set, approve, setApprove, markSaved } = useBindingDraft(
    current?.binding?.provider_kind === catalog.provider_kind
      ? current.binding
      : {
          ...blankBinding(catalog.provider_kind),
          remote_agent_id:
            initialCandidate &&
            catalog.agents.some((item) => item.id === initialCandidate)
              ? initialCandidate
              : "",
        },
    current?.auto_approve ?? true,
    editable,
  );
  const save = async () => {
    const body = bindingRequest(binding, catalog, approve);
    if (!body) throw new Error(t("cloud.bindingInvalid"));
    const result = authorizedData(
      await api.PUT(`${cloudWork}/binding/{agent_id}`, {
        params: { path },
        body,
      }),
    );
    markSaved();
    done(result);
  };
  return (
    <OperationForm
      label={t("cloud.bind")}
      disabled={!editable}

      onPendingChange={pendingChange}
      onSubmit={save}
    >
      {(pending) => {
        const blocked = pending || !editable;
        return (
          <fieldset className="operation-fieldset stack" disabled={blocked}>
            <Choice
              label={t("cloud.agentPicker")}
              value={binding.remote_agent_id}
              change={(id) =>
                set(
                  binding.provider_kind === "a13n_service"
                    ? { ...binding, remote_agent_id: id, revision_id: null }
                    : binding.provider_kind === "anthropic_managed"
                      ? { ...binding, remote_agent_id: id, version: null }
                      : { ...binding, remote_agent_id: id },
                )
              }
              resources={catalog.agents}
              disabled={blocked}
            />
            {binding.provider_kind === "a13n_service" &&
              catalog.provider_kind === "a13n_service" && (
                <A13nFields
                  binding={binding}
                  catalog={catalog}
                  set={set}
                  disabled={blocked}
                />
              )}
            {binding.provider_kind === "anthropic_managed" &&
              catalog.provider_kind === "anthropic_managed" && (
                <ClaudeFields
                  binding={binding}
                  catalog={catalog}
                  set={set}
                  disabled={blocked}
                />
              )}
            {binding.provider_kind === "openai_agents" &&
              catalog.provider_kind === "openai_agents" && (
                <OpenAiFields
                  binding={binding}
                  catalog={catalog}
                  set={set}
                  disabled={blocked}
                />
              )}
            <SettingRow
              label={t("cloud.autoApprove")}
              hint={t("cloud.autoApproveNote")}
            >
              <ToggleSwitch
                checked={approve}
                onChange={(event) => setApprove(event.currentTarget.checked)}
              />
            </SettingRow>
          </fieldset>
        );
      }}
    </OperationForm>
  );
}
