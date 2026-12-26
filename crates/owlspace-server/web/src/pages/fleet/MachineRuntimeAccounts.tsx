import { useQuery } from "@tanstack/react-query";
import { useCallback, useState } from "react";
import {
  useInteractivePollInterval,
  useResumeAfterIdlePoll,
} from "../../api/polling-activity";
import { useScopeGeneration } from "../../api/session";
import { readable } from "../../api/workspace";
import {
  CodeBlock,
  EmptyState,
  ErrorState,
  Select,
  Field,
  SettingsCard,
  Skeleton,
} from "../../components/ui";
import { useLocale } from "../../i18n/provider";
import { AccountUsage, ObservedAt } from "./AccountUsage";
import { runtimeName, type BindingPath } from "./Runtime";
import { RuntimeDeviceLogin } from "./RuntimeDeviceLogin";
import type { LoginProvider } from "./device-login";
import {
  accountProviderName,
  accountQuery,
  managedProviders,
  providerHarness,
  RUNTIME_ACCOUNT_POLL_MS,
  slotNames,
} from "./runtime-account-data";

const command = "owlspace daemon runtime-accounts --profile <alias>";

export function MachineRuntimeAccounts({
  path,
  account,
  loginScope,
  connected,
}: {
  path: Pick<BindingPath, "org" | "machine">;
  account: string;
  loginScope?: BindingPath;
  connected: boolean;
}) {
  const { t } = useLocale();
  const generation = useScopeGeneration(loginScope ?? { org: path.org });
  const pollInterval = useInteractivePollInterval(RUNTIME_ACCOUNT_POLL_MS);
  const query = useQuery(accountQuery(path, account, pollInterval));
  useResumeAfterIdlePoll(
    pollInterval !== false,
    true,
    query.dataUpdatedAt,
    RUNTIME_ACCOUNT_POLL_MS,
    query.refetch,
  );
  const data = readable(query);
  const refetch = query.refetch;
  const refresh = useCallback(() => {
    void refetch();
  }, [refetch]);
  const registrations = data?.registered_slots ?? [];
  const observations = new Map(
    data?.accounts.map((entry) => [entry.slot_id, entry]),
  );
  const labels = slotNames(registrations, observations);
  const fresh = query.isSuccess && query.fetchStatus !== "paused";
  const live = connected && fresh && data?.reporting === "enabled";
  const native = live
    ? (data?.accounts.filter(
        (entry) =>
          !entry.selectable &&
          !labels.has(entry.slot_id) &&
          (entry.native_login || entry.usage.status === "available"),
      ) ?? [])
    : [];
  const setup =
    connected &&
    fresh &&
    (data?.reporting === "unreported" || data?.reporting === "disabled");
  return (
    <SettingsCard title={t("runtimeAccounts.machineTitle")}>
      {query.isPending && <Skeleton label={t("runtimeAccounts.loading")} />}
      <ErrorState error={query.error} again={refresh} />
      {data && !live && (
        <div className="runtime-account-section" role="status">
          <p className="muted">
            {!connected || (fresh && data.reporting === "offline")
              ? t("runtimeAccounts.machineOffline")
              : !fresh
                ? t("runtimeAccounts.reporting.stale")
                : t(`runtimeAccounts.reporting.${data.reporting}`)}
          </p>
          {setup && (
            <details className="runtime-account-help">
              <summary>{t("runtimeAccounts.enableOnMachine")}</summary>
              <CodeBlock code={`${command} enable`} />
            </details>
          )}
        </div>
      )}
      {(registrations.length > 0 || native.length > 0) && (
        <ul className="runtime-account-list">
          {native.map((entry) => (
            <li key={entry.slot_id} className="runtime-account-section">
              <div className="row spread operation-wrap">
                <div className="runtime-account-identity">
                  <strong>{accountProviderName(entry.provider)}</strong>
                  {entry.native_login && (
                    <small className="muted">
                      {t("runtimeAccounts.thisMachine")}
                    </small>
                  )}
                </div>
                {entry.usage.status !== "available" && entry.native_login && (
                  <small className="muted">
                    {t(`runtimeAccounts.native.${entry.native_login}`)}
                  </small>
                )}
              </div>
              <AccountUsage usage={entry.usage} />
            </li>
          ))}
          {registrations.map((slot) => {
            const observation = observations.get(slot.slot_id);
            return (
              <li key={slot.slot_id} className="runtime-account-section">
                <div className="runtime-account-identity">
                  <strong>
                    <bdi>{labels.get(slot.slot_id)}</bdi>
                  </strong>
                  {observation?.alias && (
                    <small className="muted">
                      {accountProviderName(slot.provider)}
                    </small>
                  )}
                </div>
                {live && observation?.usage.status === "available" && (
                  <AccountUsage usage={observation.usage} />
                )}
                {live && !observation?.selectable && (
                  <small className="muted">
                    {t(
                      observation?.usage.status === "expired"
                        ? "runtimeAccounts.expired"
                        : "runtimeAccounts.unobserved",
                    )}
                  </small>
                )}
                <details className="runtime-account-help runtime-account-reference">
                  <summary>{t("runtimeAccounts.localDetails")}</summary>
                  <div className="stack">
                    <p className="muted">
                      <code dir="ltr">{slot.slot_id}</code>
                    </p>
                    {live && observation && (
                      <ObservedAt at={observation.observed_at} />
                    )}
                    <CodeBlock
                      code={`${command} label --slot ${slot.slot_id} --name <label>`}
                    />
                    <CodeBlock
                      code={`${command} unregister --slot ${slot.slot_id}`}
                    />
                  </div>
                </details>
              </li>
            );
          })}
        </ul>
      )}
      {live && !registrations.length && !native.length && (
        <EmptyState variant="section" title={t("runtimeAccounts.noSlots")} />
      )}
      {data && !setup && (
        <AddAccount
          key={`${account}:${path.org}:${path.machine}:${loginScope?.workspace ?? ""}:${generation}`}
          account={account}
          loginScope={loginScope}
          webProviders={live ? data.device_login_providers : []}
          refresh={refresh}
        />
      )}
    </SettingsCard>
  );
}

const localProviders = Array.from(managedProviders.keys(), (value) => ({
  value,
  label: runtimeName(value),
}));

function AddAccount({
  account,
  loginScope,
  webProviders,
  refresh,
}: {
  account: string;
  loginScope: BindingPath | undefined;
  webProviders: LoginProvider[];
  refresh: () => void;
}) {
  const { t } = useLocale();
  const [provider, setProvider] = useState("codex");
  const [region, setRegion] = useState("global");
  const [active, setActive] = useState(false);
  const web = webProviders.find((entry) => providerHarness(entry) === provider);
  const hint =
    provider === "minimax-code"
      ? "runtimeAccounts.localAddMiniMax"
      : provider === "kimi-code"
        ? "runtimeAccounts.localAddKimi"
        : provider === "qwen-code"
          ? "runtimeAccounts.localAddQwen"
          : provider === "opencode"
            ? "runtimeAccounts.localAddOpenCode"
            : undefined;
  return (
    <details className="runtime-account-section runtime-account-help">
      <summary>{t("runtimeAccounts.add")}</summary>
      <div className="stack">
        <Field label={t("runtimeAccounts.localProvider")}>
          <Select
            value={provider}
            disabled={active}
            onValueChange={setProvider}
            options={localProviders}
          />
        </Field>
        {loginScope && (
          <RuntimeDeviceLogin
            binding={loginScope}
            account={account}
            provider={web}
            onActiveChange={setActive}
            refresh={refresh}
          />
        )}
        {web && !loginScope && (
          <p className="muted">{t("runtimeAccounts.writeRequired")}</p>
        )}
        <details className="runtime-account-help">
          <summary>{t("runtimeAccounts.localAdd")}</summary>
          <div className="stack">
            <p className="muted">{t("runtimeAccounts.localAddHint")}</p>
            {provider === "minimax-code" && (
              <Field label={t("runtimeAccounts.localRegion")}>
                <Select
                  value={region}
                  onValueChange={setRegion}
                  options={[
                    { value: "global", label: "global" },
                    { value: "cn", label: "cn" },
                  ]}
                />
              </Field>
            )}
            {hint && <p className="muted">{t(hint)}</p>}
            <ol>
              <li>
                <CodeBlock code={`${command} prepare --provider ${provider}`} />
              </li>
              <li>
                <CodeBlock
                  code={`${command} login --slot <id>${provider === "minimax-code" ? ` --region ${region}` : ""}`}
                />
              </li>
              <li>
                <CodeBlock code={`${command} register --slot <id>`} />
              </li>
            </ol>
          </div>
        </details>
      </div>
    </details>
  );
}
