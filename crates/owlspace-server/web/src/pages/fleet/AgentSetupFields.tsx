import { workspaceKey } from "../../api/query-keys.ts";
import { useQuery } from "@tanstack/react-query";
import { useEffect, useState } from "react";
import {
  api,
  required,
  scopedSessionProof,
  useScopeGeneration,
  type Schema,
} from "../../api/session";
import { readable } from "../../api/workspace";
import {
  Button,
  ErrorState,
  Field,
  Input,
  Option,
  Select,
} from "../../components/ui";
import { useAction } from "../../components/ui/action";
import { useLocale } from "../../i18n/provider";
import type { BindingPath } from "./Runtime";

type RuntimeOption = Schema<"RuntimeConfigOption">;
type CatalogHarness = Schema<"RuntimeCatalogHarness">;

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
    queryKey: workspaceKey(params, "runtime-preview", "catalog", {
      machineId: params.machine,
      harness: params.harness,
      generation,
    }),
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
