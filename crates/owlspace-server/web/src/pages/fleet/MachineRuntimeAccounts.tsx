import { useQuery } from "@tanstack/react-query";
import { useCallback, useState } from "react";
import { useScopeGeneration } from "../../api/session";
import { readable } from "../../api/workspace";
import {
  CodeBlock,
  EmptyState,
  ErrorState,
  Pill,
  Select,
  SettingRow,
  SettingsCard,
  Skeleton,
} from "../../components/ui";
import { useLocale } from "../../i18n/provider";
import { AccountUsage, ObservedAt } from "./AccountUsage";
import { runtimeName, type BindingPath } from "./Runtime";
import { RuntimeDeviceLogin } from "./RuntimeDeviceLogin";
import {
  accountProviderName,
  accountQuery,
  managedProviders,
  type Observation,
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
  const query = useQuery(accountQuery(path, account));
  const data = readable(query);
  const refetch = query.refetch;
  const refresh = useCallback(() => {
    void refetch();
  }, [refetch]);
  const registrations = data?.registered_slots ?? [];
  const observations = new Map(
    data?.accounts.map((entry) => [entry.slot_id, entry]),
  );
  const registeredIds = new Set(registrations.map((slot) => slot.slot_id));
  const nativeDefaults =
    data?.accounts.filter(
      (entry) => !entry.selectable && !registeredIds.has(entry.slot_id),
    ) ?? [];
  const webProviders = data?.device_login_providers ?? [];
  return (
    <SettingsCard
      title={t("runtimeAccounts.machineTitle")}
      detail={t("runtimeAccounts.machineHint")}
    >
      {query.isPending && <Skeleton label={t("runtimeAccounts.loading")} />}
      <ErrorState error={query.error} again={refresh} />
      {data && data.reporting !== "enabled" && (
        <div className="runtime-account-section" role="status">
          <p className="muted">
            {t(`runtimeAccounts.reporting.${data.reporting}`)}
          </p>
          {(data.reporting === "unreported" ||
            data.reporting === "disabled") && (
            <CodeBlock code={`${command} enable`} singleLine />
          )}
        </div>
      )}
      {data && (
        <>
          {registrations.length + nativeDefaults.length > 0 && (
            <details className="runtime-account-section runtime-account-help">
              <summary>
                {t("runtimeAccounts.machineDirectory", {
                  count: registrations.length + nativeDefaults.length,
                })}
              </summary>
              <ul className="runtime-account-list runtime-account-directory">
                {registrations.map((registration, index) => {
                  const observation = observations.get(registration.slot_id);
                  return (
                    <MachineAccount
                      key={registration.slot_id}
                      runtime={accountProviderName(registration.provider)}
                      alias={observation?.alias}
                      reference={registration.slot_id.slice(-8)}
                      observation={observation}
                      label={`#${index + 1}`}
                    />
                  );
                })}
                {nativeDefaults.map((observation) => (
                  <MachineAccount
                    key={observation.slot_id}
                    runtime={accountProviderName(observation.provider)}
                    observation={observation}
                    label={t("runtimeAccounts.defaultSlot")}
                  />
                ))}
              </ul>
            </details>
          )}
          {data.reporting === "enabled" &&
            !registrations.length &&
            !nativeDefaults.length && (
              <EmptyState
                variant="section"
                title={t("runtimeAccounts.noSlots")}
              />
            )}
        </>
      )}
      {loginScope && (
        <RuntimeDeviceLogin
          key={`${account}:${path.org}:${path.machine}:${loginScope.workspace}:${generation}`}
          binding={loginScope}
          account={account}
          providers={
            connected && data?.reporting === "enabled" ? webProviders : []
          }
          refresh={refresh}
        />
      )}
      {webProviders.length > 0 && !loginScope && (
        <p className="runtime-account-section muted">
          {t("runtimeAccounts.writeRequired")}
        </p>
      )}
      {data && <LocalRegistration registered={registrations.length > 0} />}
    </SettingsCard>
  );
}

function MachineAccount({
  runtime,
  alias,
  reference,
  observation,
  label,
}: {
  runtime: string;
  alias?: string | null | undefined;
  reference?: string;
  observation: Observation | undefined;
  label: string;
}) {
  const { t } = useLocale();
  return (
    <li className="runtime-account-section">
      <div className="row spread operation-wrap runtime-account-heading">
        <div className="runtime-account-identity">
          <strong>
            <bdi>{alias || runtime}</bdi>
          </strong>
          {alias && <small className="muted">{runtime}</small>}
          {reference && (
            <code className="muted" dir="ltr">
              {reference}
            </code>
          )}
        </div>
        <Pill>{label}</Pill>
      </div>
      {observation ? (
        <>
          <AccountUsage usage={observation.usage} />
          <ObservedAt at={observation.observed_at} />
        </>
      ) : (
        <p className="muted">{t("runtimeAccounts.unobserved")}</p>
      )}
    </li>
  );
}

const localProviders = Object.keys(managedProviders).map((value) => ({
  value,
  label: runtimeName(value),
}));

function LocalRegistration({ registered }: { registered: boolean }) {
  const { t } = useLocale();
  const [provider, setProvider] = useState("codex");
  const [region, setRegion] = useState("global");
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
      <summary>{t("runtimeAccounts.localAdd")}</summary>
      <div className="stack">
        <p className="muted">{t("runtimeAccounts.localAddHint")}</p>
        <SettingRow label={t("runtimeAccounts.localProvider")}>
          <Select
            value={provider}
            onValueChange={setProvider}
            options={localProviders}
          />
        </SettingRow>
        {provider === "minimax-code" && (
          <SettingRow label={t("runtimeAccounts.localRegion")}>
            <Select
              value={region}
              onValueChange={setRegion}
              options={[
                { value: "global", label: "global" },
                { value: "cn", label: "cn" },
              ]}
            />
          </SettingRow>
        )}
        {hint && <p className="muted">{t(hint)}</p>}
        <ol>
          <li>
            <CodeBlock
              key={provider}
              code={`${command} prepare --provider ${provider}`}
              singleLine
            />
          </li>
          <li>
            <CodeBlock
              key={`${provider}:${region}`}
              code={`${command} login --slot <id>${provider === "minimax-code" ? ` --region ${region}` : ""}`}
              singleLine
            />
          </li>
          <li>
            <CodeBlock code={`${command} register --slot <id>`} singleLine />
          </li>
        </ol>
        {registered && (
          <details className="runtime-account-help">
            <summary>{t("runtimeAccounts.aliases")}</summary>
            <div className="stack">
              <p className="muted">{t("runtimeAccounts.labelHint")}</p>
              <CodeBlock
                code={`${command} label --slot <id> --name <label>`}
                singleLine
              />
              <p className="muted">{t("runtimeAccounts.unregisterHint")}</p>
              <CodeBlock
                code={`${command} unregister --slot <id>`}
                singleLine
              />
            </div>
          </details>
        )}
      </div>
    </details>
  );
}
