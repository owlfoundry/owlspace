import { accountKey, orgKey, type AppQueryKey } from "../api/query-keys.ts";
import { useLocale } from "../i18n/provider";
import { useEffect, useState } from "react";
import { guardMode, guardOverride } from "../api/loop-guard";
import { skipToken, useQuery } from "@tanstack/react-query";
import {
  api,
  identityEpoch,
  queryClient,
  required,
  type Schema,
} from "../api/session";
import {
  readable,
  workspaceApi,
  workspaceKey,
  type Scope,
} from "../api/workspace";
import {
  Button,
  ErrorState,
  FormActions,
  NumberStepper,
  SegmentedControl,
  SettingRow,
  SettingsCard,
  Skeleton,
} from "./ui";
import { field, useAction } from "./ui/action";
import { useNavigationDraft, useNavigationLock } from "./ui/navigation-lock";

type Threshold = Schema<"LoopGuardThreshold">;
export type Policy = Schema<"LoopGuardPolicy">;
const defaults = {
  warning: { value: 15, source: "system" },
  hard_stop: { value: 30, source: "system" },
} as const;
const orgApi = "/api/browser/organizations/{org}/loop-guard-policy";
const wsApi = `${workspaceApi}/loop-guard-policy` as const;
export const readThreshold = (data: FormData, name: string) => {
  const value = field(data, name);
  const numeric = value === "" ? null : Number(value);
  return guardOverride(guardMode(numeric), numeric ?? 0);
};

export function guardDraftValue(value: number | null | undefined) {
  return value == null ? "Inherit" : value === 0 ? "Off" : String(value);
}

export function parseGuardDraft(value: string) {
  return value === "Inherit" ? null : value === "Off" ? 0 : Number(value);
}

function isInheritedLoopGuardQuery(
  [key]: AppQueryKey,
  scope: Scope | { org: string },
) {
  if (key.scope !== "workspace" || key.orgId !== scope.org) return false;
  if ("workspace" in scope && key.workspaceId !== scope.workspace) return false;
  return (
    (key.domain === "boards" && key.resource === "list") ||
    (key.domain === "board" && key.resource === "settings") ||
    (key.domain === "channels" &&
      (key.resource === "list" || key.resource === "detail"))
  );
}

export function GuardThreshold({
  name,
  label,
  value,
  effective,
  disabled = false,
  draft,
}: {
  name: string;
  label: string;
  value?: number | null;
  disabled?: boolean;
  draft?: { value: string; change: (_value: string) => void };
  effective?: Threshold | undefined;
}) {
  const { t } = useLocale();
  const [localMode, setMode] = useState(guardMode(value));
  const [localCustom, setCustom] = useState(
    String(
      value && value > 0
        ? value
        : effective?.value ||
            (name === "warning"
              ? defaults.warning.value
              : defaults.hard_stop.value),
    ),
  );
  const mode = draft
    ? draft.value === "Inherit"
      ? "inherit"
      : draft.value === "Off"
        ? "off"
        : "custom"
    : localMode;
  const custom = draft && mode === "custom" ? draft.value : localCustom;
  const override = guardOverride(mode, Number(custom));
  return (
    <SettingRow
      label={label}
      hint={
        effective &&
        t("guard.effective", {
          value: effective.value === 0 ? t("loopGuard.off") : effective.value,
          source: t(`guard.source.${effective.source}`),
        })
      }
    >
      <div className="stack guard-mode">
        <SegmentedControl
          label={t("guard.mode", { label })}
          value={mode}
          disabled={disabled}
          onChange={(next) => {
            if (draft) {
              draft.change(
                next === "custom"
                  ? localCustom
                  : next === "inherit"
                    ? "Inherit"
                    : "Off",
              );
            } else setMode(next);
          }}
          options={[
            { value: "inherit", label: t("loopGuard.inherit") },
            { value: "custom", label: t("loopGuard.custom") },
            { value: "off", label: t("loopGuard.off") },
          ]}
        />
        {mode === "custom" ? (
          <NumberStepper
            name={name}
            controlSize="sm"
            label={label}
            value={custom}
            min={1}
            max={2147483647}
            required
            disabled={disabled}
            onChange={(next) => {
              setCustom(next);
              draft?.change(next);
            }}
          />
        ) : (
          <input type="hidden" name={name} value={override ?? ""} />
        )}
      </div>
    </SettingRow>
  );
}

export function GuardPolicy({
  scope,
  canReadOrg = false,
  editable,
}: {
  scope: Scope | { org: string };
  canReadOrg?: boolean;
  editable: boolean;
}) {
  const { t } = useLocale();
  const action = useAction();
  const [draft, setDraft] = useState<{
    base: Policy;
    warning: string;
    hard_stop: string;
  }>();
  const [conflicted, setConflicted] = useState(false);
  const wsPath = "workspace" in scope ? scope : undefined;
  const organization = !wsPath;
  const orgPath = { org: scope.org };
  const organizationKey = orgKey(scope.org, "organization-guard", "policy");
  const workspaceGuardKey = wsPath
    ? workspaceKey(wsPath, "loop-guard-policy", "policy")
    : accountKey("workspace-guard-idle", "disabled");
  const inherited = useQuery({
    queryKey: organizationKey,
    enabled: organization || canReadOrg,
    meta: { clearOnAccessLoss: true },
    queryFn: async ({ signal }) =>
      required(await api.GET(orgApi, { params: { path: orgPath }, signal })),
  });
  const workspace = useQuery({
    queryKey: workspaceGuardKey,
    queryFn: wsPath
      ? async ({ signal }) =>
          required(await api.GET(wsApi, { params: { path: wsPath }, signal }))
      : skipToken,
    meta: { clearOnAccessLoss: true },
  });
  const current = organization ? inherited : workspace;
  const policy = readable(current);
  const parent = !organization && canReadOrg ? readable(inherited) : null;
  function edit(name: keyof Policy, value: string) {
    if (!policy) return;
    setDraft((old) => ({
      ...(old ?? {
        base: policy,
        warning: guardDraftValue(policy.warning),
        hard_stop: guardDraftValue(policy.hard_stop),
      }),
      [name]: value,
    }));
  }
  const dirty =
    draft &&
    policy &&
    (draft.warning !== guardDraftValue(policy.warning) ||
      draft.hard_stop !== guardDraftValue(policy.hard_stop));
  const baseChanged =
    draft &&
    policy &&
    (guardDraftValue(policy.warning) !== guardDraftValue(draft.base.warning) ||
      guardDraftValue(policy.hard_stop) !==
        guardDraftValue(draft.base.hard_stop));
  const hasUnsaved =
    editable && Boolean(draft && (dirty || conflicted || baseChanged));
  useNavigationDraft(hasUnsaved);
  useNavigationLock(action.pending);
  useEffect(() => {
    if (!editable || !policy) {
      setDraft(undefined);
      setConflicted(false);
    }
  }, [editable, policy]);
  function effective(name: keyof Policy): Threshold | undefined {
    const value = policy?.[name];
    if (value != null)
      return { value, source: organization ? "organization" : "workspace" };
    if (!organization && !parent) return undefined;
    const orgValue = parent?.[name];
    return orgValue == null
      ? defaults[name]
      : { value: orgValue, source: "organization" };
  }
  return (
    <section className="section">
      <h2>
        {organization
          ? t("loopGuard.organizationAutomaticRunLimits")
          : t("limits.automatic")}
      </h2>
      <p className="muted">
        {t("loopGuard.warningNotifiesPeopleHardStopPausesSubsequent")}
      </p>
      {current.isPending && (
        <Skeleton label={t("loopGuard.loadingAutomaticRunLimitsPolicy")} />
      )}
      <ErrorState error={current.error} />
      {policy && (
        <SettingsCard
          title={t("limits.thresholds")}
          detail={t("loopGuard.chooseHowManyWakesAThreadCan")}
        >
          <form
            className="settings-card-form"
            onSubmit={(event) => {
              event.preventDefault();
              if (
                !editable ||
                action.pending ||
                !draft ||
                !dirty ||
                conflicted ||
                baseChanged
              )
                return;
              const form = new FormData(event.currentTarget);
              const targetKey = organization
                ? organizationKey
                : workspaceGuardKey;
              const targetQuery = queryClient.getQueryCache().find({
                queryKey: targetKey,
                exact: true,
              });
              const startIdentity = identityEpoch();
              const isSameOwner = () =>
                identityEpoch() === startIdentity &&
                targetQuery !== undefined &&
                queryClient.getQueryCache().find({
                  queryKey: targetKey,
                  exact: true,
                }) === targetQuery &&
                targetQuery.state.data !== undefined;
              void action.run(async () => {
                const body = {
                  expected: draft.base,
                  policy: {
                    warning: readThreshold(form, "warning"),
                    hard_stop: readThreshold(form, "hard_stop"),
                  },
                };
                const result = wsPath
                  ? await api.PUT(wsApi, { params: { path: wsPath }, body })
                  : await api.PUT(orgApi, { params: { path: orgPath }, body });
                if (!isSameOwner()) return;
                if (result.response.status === 409) {
                  setConflicted(true);
                  await current.refetch();
                  return;
                }
                const saved = required(result);
                await queryClient.cancelQueries({
                  queryKey: targetKey,
                  exact: true,
                });
                if (!isSameOwner()) return;
                queryClient.setQueryData<Policy>(targetKey, (prev) =>
                  prev ? saved : prev,
                );
                setConflicted(false);
                setDraft(undefined);
                void queryClient.invalidateQueries({
                  predicate: ({ queryKey }) =>
                    isInheritedLoopGuardQuery(queryKey, scope),
                });
              });
            }}
          >
            <fieldset
              className="operation-fieldset settings-card-fieldset"
              disabled={!editable || action.pending}
            >
              <GuardThreshold
                name="warning"
                label={t("limits.warning")}
                disabled={!editable || action.pending}
                value={policy.warning}
                effective={effective("warning")}
                draft={{
                  value: draft?.warning ?? guardDraftValue(policy.warning),
                  change: (value) => edit("warning", value),
                }}
              />
              <GuardThreshold
                name="hard_stop"
                label={t("limits.hardStop")}
                disabled={!editable || action.pending}
                value={policy.hard_stop}
                effective={effective("hard_stop")}
                draft={{
                  value: draft?.hard_stop ?? guardDraftValue(policy.hard_stop),
                  change: (value) => edit("hard_stop", value),
                }}
              />
            </fieldset>
            <ErrorState error={action.error} />
            {draft && (conflicted || baseChanged) && (
              <div className="product-conflict stack" role="status">
                <p>{t("settingsForm.settingsChangedOnTheServerYourEdits")}</p>
                <p>
                  {t("settingsForm.currentServerValues")}{" "}
                  {guardDraftValue(policy.warning) === "Inherit"
                    ? t("loopGuard.inherit")
                    : guardDraftValue(policy.warning) === "Off"
                      ? t("loopGuard.off")
                      : policy.warning}{" "}
                  /{" "}
                  {guardDraftValue(policy.hard_stop) === "Inherit"
                    ? t("loopGuard.inherit")
                    : guardDraftValue(policy.hard_stop) === "Off"
                      ? t("loopGuard.off")
                      : policy.hard_stop}
                </p>
                <div className="row">
                  <Button
                    disabled={current.isFetching || !!current.error}
                    onClick={() => {
                      setDraft({ ...draft, base: policy });
                      setConflicted(false);
                    }}
                  >
                    {t("settingsForm.retryChanges")}
                  </Button>
                  <Button
                    onClick={() => {
                      setDraft(undefined);
                      setConflicted(false);
                    }}
                  >
                    {t("settingsForm.discardEdits")}
                  </Button>
                </div>
              </div>
            )}
            {editable && (
              <FormActions>
                {dirty && !baseChanged && !conflicted && (
                  <Button
                    variant="quiet"
                    disabled={action.pending}
                    onClick={() => {
                      setDraft(undefined);
                      setConflicted(false);
                    }}
                  >
                    {t("common.cancel")}
                  </Button>
                )}
                <Button
                  type="submit"
                  variant={
                    dirty && !baseChanged && !conflicted
                      ? "primary"
                      : "secondary"
                  }
                  disabled={
                    action.pending || !dirty || baseChanged || conflicted
                  }
                >
                  {t("limits.save")}
                </Button>
              </FormActions>
            )}
          </form>
        </SettingsCard>
      )}
    </section>
  );
}

export function GuardPaused({
  allowResume,
  resume,
}: {
  allowResume: boolean;
  resume: (_request: string) => Promise<void>;
}) {
  const { t } = useLocale();
  const action = useAction();
  return (
    <aside className="notice stack" role="status">
      <strong>{t("loopGuard.automaticRunLimitsPaused")}</strong>
      <span>{t("loopGuard.resumeResetsTheWakeupCounterItDoes")}</span>
      {allowResume && (
        <Button
          disabled={action.pending}
          onClick={() => void action.run(() => resume(crypto.randomUUID()))}
        >
          {t("limits.resume")}
        </Button>
      )}
      <ErrorState error={action.error} />
    </aside>
  );
}
