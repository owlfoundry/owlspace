import { queryOptions, useQuery } from "@tanstack/react-query";
import { useCallback, useEffect, useRef, useState } from "react";
import {
  api,
  ApiError,
  checkApiResult,
  required,
  sessionProof,
  useScopeGeneration,
  type Schema,
} from "../../api/session";
import { workspaceKey } from "../../api/workspace-cache";
import {
  Button,
  ErrorState,
  Select,
  SettingRow,
  SettingsCard,
  Skeleton,
  ToggleSwitch,
} from "../../components/ui";
import { useAction } from "../../components/ui/action";
import { useLocale } from "../../i18n/provider";
import { runtimeName, type AgentPath, type BindingPath } from "./Runtime";
import {
  DeviceLoginSession,
  loginActive,
  type DeviceLoginState,
  type LoginProvider,
} from "./device-login";

const machineRoute =
  "/api/browser/organizations/{org}/machines/{machine}/runtime-accounts";
const usageRoute =
  "/api/browser/organizations/{org}/workspaces/{workspace}/machines/{machine}/agents/{agent}/runtime-usage";
const selectionRoute =
  "/api/browser/organizations/{org}/workspaces/{workspace}/machines/{machine}/agents/{agent}/runtime-account";
const loginRoute =
  "/api/browser/organizations/{org}/workspaces/{workspace}/machines/{machine}/runtime-logins/{operation}";

const accountQuery = (
  path: Pick<BindingPath, "org" | "machine">,
  account: string,
) =>
  queryOptions({
    queryKey: ["runtime-accounts", path.org, path.machine, account],
    queryFn: async ({ signal }) =>
      required(await api.GET(machineRoute, { params: { path }, signal })),
    meta: { clearOnAccessLoss: true },
    refetchInterval: 45_000,
    gcTime: 0,
  });

function Usage({ usage }: { usage: Schema<"RuntimeUsage"> }) {
  const { t, locale } = useLocale();
  if (usage.status !== "available") {
    return <p className="muted">{t(`runtimeAccounts.${usage.status}`)}</p>;
  }
  return (
    <div className="runtime-account-use">
      {usage.windows.map((window, index) => {
        const label = window.duration_minutes
          ? window.duration_minutes % 1440 === 0
            ? t("runtimeAccounts.windowDays", {
                count: window.duration_minutes / 1440,
              })
            : window.duration_minutes % 60 === 0
              ? t("runtimeAccounts.windowHours", {
                  count: window.duration_minutes / 60,
                })
              : t("runtimeAccounts.windowMinutes", {
                  count: window.duration_minutes,
                })
          : t("runtimeAccounts.window");
        const percent = window.used_percent;
        const reading =
          percent == null
            ? t("runtimeAccounts.limitReached")
            : t("runtimeAccounts.usedPercent", {
                used: new Intl.NumberFormat(locale, {
                  style: "percent",
                  maximumFractionDigits: 1,
                }).format(percent / 100),
              });
        const description = window.bucket
          ? t("runtimeAccounts.bucketWindow", {
              bucket: t(`runtimeAccounts.bucket.${window.bucket}`),
              window: label,
            })
          : label;
        return (
          <div
            key={`${window.duration_minutes ?? "window"}-${index}`}
            className="runtime-account-window"
          >
            <div className="row between">
              <span>{description}</span>
              <strong>{reading}</strong>
            </div>
            {percent != null && (
              <progress aria-label={description} value={percent} max={100} />
            )}
            {window.resets_at != null && (
              <small className="muted">
                {t("runtimeAccounts.resets", {
                  time: new Intl.DateTimeFormat(locale, {
                    dateStyle: "medium",
                    timeStyle: "short",
                  }).format(window.resets_at * 1000),
                })}
              </small>
            )}
          </div>
        );
      })}
      {usage.credits != null && (
        <SettingRow label={t("runtimeAccounts.credits")}>
          <bdi>{usage.credits}</bdi>
        </SettingRow>
      )}
      {usage.balance && (
        <SettingRow label={t("runtimeAccounts.balance")}>
          <bdi>
            {usage.balance.amount} {usage.balance.currency}
          </bdi>
        </SettingRow>
      )}
    </div>
  );
}

function providerHarness(provider: Schema<"RuntimeAccountProvider">) {
  return provider.replaceAll("_", "-");
}

function accountProviderName(provider: Schema<"RuntimeAccountProvider">) {
  return runtimeName(providerHarness(provider));
}

const localRuntimes = {
  codex: ["codex login --device-auth", "direct"],
  claude: ["claude → /login", "turn"],
  antigravity: ["agy login --no-browser", "direct"],
  copilot: ["copilot login", "direct"],
  opencode: ["opencode auth login", "turn"],
  "a13n-harness-ui": ["a13n-harness-ui login <provider>", "unsupported"],
  openclaw: ["openclaw models status --agent <agent>", "unsupported"],
  "kimi-code": ["kimi login", "direct"],
  "grok-build": ["grok login --device-auth", "direct"],
  "minimax-code": [
    "mcode acp login --profile <name> --region <region> --no-browser",
    "unsupported",
  ],
  kiro: ["kiro-cli login --use-device-flow", "direct"],
  "qwen-code": ["qwen → /auth", "exhaustion"],
  qoder: ["qodercli → /login", "direct"],
  cursor: ["cursor-agent login", "unsupported"],
  codebuddy: ["codebuddy → /login", "unsupported"],
  trae: ["traecli login", "turn"],
  gemini: ["gemini → /auth", "unsupported"],
  "deepseek-harness": ["dsh", "unsupported"],
} as const;

function localRuntime(harness: string) {
  return Object.hasOwn(localRuntimes, harness)
    ? localRuntimes[harness as keyof typeof localRuntimes]
    : undefined;
}

function NativeHelp({
  harnesses,
  aliases = false,
}: {
  harnesses: string[];
  aliases?: boolean;
}) {
  const { t } = useLocale();
  const supported = [...new Set(harnesses)].filter(localRuntime);
  if (!supported.length && !aliases) return null;
  return (
    <details className="runtime-account-help">
      <summary>{t("runtimeAccounts.nativeHelp")}</summary>
      {supported.map((harness) => {
        const instruction = localRuntime(harness);
        if (!instruction) return null;
        const [command, support] = instruction;
        return (
          <div className="runtime-account-instruction" key={harness}>
            <strong>{runtimeName(harness)}</strong>
            <code dir="ltr">{command}</code>
            {support !== "direct" && (
              <small className="muted">
                {t(`runtimeAccounts.support.${support}`)}
              </small>
            )}
          </div>
        );
      })}
      {aliases && (
        <div className="runtime-account-instruction">
          <strong>{t("runtimeAccounts.aliases")}</strong>
          <code dir="ltr">
            owlspace daemon runtime-accounts --profile &lt;alias&gt; label
            --slot &lt;suffix&gt; --name &lt;label&gt;
          </code>
          <small className="muted">{t("runtimeAccounts.labelHint")}</small>
        </div>
      )}
    </details>
  );
}

function ObservedAt({ at }: { at: number }) {
  const { t, locale } = useLocale();
  return (
    <small className="muted">
      {t("runtimeAccounts.observed", {
        time: new Intl.DateTimeFormat(locale, {
          dateStyle: "medium",
          timeStyle: "short",
        }).format(at * 1000),
      })}
    </small>
  );
}

function slotName(
  slot: Schema<"RuntimeAccountObservation">,
  defaultName: string,
) {
  return slot.selectable
    ? `${slot.alias || accountProviderName(slot.provider)} · ${slot.slot_id.slice(-8)}`
    : `${accountProviderName(slot.provider)} · ${defaultName}`;
}

export function AgentRuntimeAccounts({
  path,
  account,
  owner,
  edit,
  harness,
}: {
  path: AgentPath;
  account: string;
  owner: boolean;
  edit: boolean;
  harness: string | null | undefined;
}) {
  const { t } = useLocale();
  const provider =
    harness === "codex"
      ? "codex"
      : harness === "kimi-code"
        ? "kimi_code"
        : undefined;
  const canSelect = !!provider;
  const action = useAction();
  const usage = useQuery({
    queryKey: workspaceKey(
      path,
      "fleet",
      "runtime-usage",
      path.machine,
      path.agent,
      account,
    ),
    queryFn: async ({ signal }) =>
      required(await api.GET(usageRoute, { params: { path }, signal })),
    meta: { clearOnAccessLoss: true },
    refetchInterval: 45_000,
    gcTime: 0,
  });
  const accounts = useQuery({
    ...accountQuery({ org: path.org, machine: path.machine }, account),
    enabled: owner,
  });
  const data = usage.isError ? undefined : usage.data;
  const directory = owner && !accounts.isError ? accounts.data : undefined;
  const slots =
    directory?.accounts.filter(
      (slot) => slot.selectable && slot.provider === provider,
    ) ?? [];
  const desired = data?.desired_slot_id ?? "";
  const native = harness ? localRuntime(harness) : undefined;
  const matching = directory?.accounts.find(
    (slot) =>
      providerHarness(slot.provider) === harness &&
      (desired ? slot.slot_id === desired : !slot.selectable),
  );
  const missingLink =
    !owner || !native
      ? "runtimeAccounts.noLink"
      : native[1] === "unsupported"
        ? "runtimeAccounts.support.unsupported"
        : directory && directory.reporting !== "enabled"
          ? (`runtimeAccounts.reporting.${directory.reporting}` as const)
          : matching && matching.usage.status !== "available"
            ? (`runtimeAccounts.${matching.usage.status}` as const)
            : "runtimeAccounts.unobserved";
  const proof = () =>
    sessionProof(account, { org: path.org, workspace: path.workspace });
  const share = (share_runtime_usage: boolean) =>
    action.run(async () => {
      const headers = proof()();
      checkApiResult(
        await api.PUT(usageRoute, {
          params: { path },
          headers,
          body: { share_runtime_usage },
        }),
      );
      await usage.refetch();
    });
  const select = (slot_id: string) =>
    action.run(async () => {
      const headers = proof()();
      checkApiResult(
        await api.PUT(selectionRoute, {
          params: { path },
          headers,
          body: { slot_id: slot_id || null },
        }),
      );
      await usage.refetch();
    });
  return (
    <SettingsCard title={t("runtimeAccounts.agentTitle")}>
      {usage.isPending && <Skeleton label={t("runtimeAccounts.loading")} />}
      <ErrorState error={usage.error ?? action.error} />
      {data?.account && (
        <div className="runtime-account-overview">
          <div className="row between operation-wrap">
            <strong>{accountProviderName(data.account.provider)}</strong>
            <ObservedAt at={data.account.observed_at} />
          </div>
          <p className="muted">{t("runtimeAccounts.sharedPool")}</p>
          <Usage usage={data.account.usage} />
        </div>
      )}
      {data && !data.account && (
        <p className="runtime-account-note muted">{t(missingLink)}</p>
      )}
      {owner && data && data.share_runtime_usage != null && (
        <SettingRow
          label={t("runtimeAccounts.share")}
          hint={t("runtimeAccounts.shareHint")}
        >
          <ToggleSwitch
            aria-label={t("runtimeAccounts.share")}
            checked={data.share_runtime_usage}
            disabled={!edit || action.pending}
            onChange={(event) => void share(event.currentTarget.checked)}
          />
        </SettingRow>
      )}
      {owner && data && (canSelect || desired) && (
        <SettingRow
          label={t("runtimeAccounts.selection")}
          hint={t("runtimeAccounts.selectionHint")}
        >
          <Select
            aria-label={t("runtimeAccounts.selection")}
            value={desired}
            disabled={!edit || action.pending || (!desired && !slots.length)}
            onValueChange={(slot) => void select(slot)}
            options={[
              { value: "", label: t("runtimeAccounts.defaultSlot") },
              ...(desired && !slots.some((slot) => slot.slot_id === desired)
                ? [
                    {
                      value: desired,
                      label: t("runtimeAccounts.unavailableSlot", {
                        slot: desired.slice(-8),
                      }),
                      disabled: true,
                    },
                  ]
                : []),
              ...slots.map((slot) => ({
                value: slot.slot_id,
                label: slotName(slot, t("runtimeAccounts.defaultSlot")),
              })),
            ]}
          />
        </SettingRow>
      )}
      {owner &&
        harness &&
        data &&
        data.account?.usage.status !== "available" && (
          <NativeHelp harnesses={[harness]} />
        )}
    </SettingsCard>
  );
}

export function MachineRuntimeAccounts({
  path,
  account,
  loginScope,
  connected,
  runtimes,
}: {
  path: Pick<BindingPath, "org" | "machine">;
  account: string;
  loginScope?: BindingPath;
  connected: boolean;
  runtimes: string[];
}) {
  const { t } = useLocale();
  const generation = useScopeGeneration(loginScope ?? { org: path.org });
  const query = useQuery(accountQuery(path, account));
  const data = query.isError ? undefined : query.data;
  const refetch = query.refetch;
  const refresh = useCallback(() => {
    void refetch();
  }, [refetch]);
  return (
    <SettingsCard title={t("runtimeAccounts.machineTitle")}>
      {query.isPending && <Skeleton label={t("runtimeAccounts.loading")} />}
      <ErrorState error={query.error} again={() => void query.refetch()} />
      {data && (
        <>
          <p className="runtime-account-note muted" role="status">
            {t(`runtimeAccounts.reporting.${data.reporting}`)}
          </p>
          {data.reporting === "unreported" || data.reporting === "disabled" ? (
            <div className="runtime-account-slot">
              <code dir="ltr">
                owlspace daemon runtime-accounts --profile &lt;alias&gt; enable
              </code>
            </div>
          ) : null}
        </>
      )}
      {loginScope && (
        <DeviceLogin
          key={`${account}:${path.org}:${path.machine}:${loginScope.workspace}:${generation}`}
          binding={loginScope}
          account={account}
          providers={connected ? (data?.device_login_providers ?? []) : []}
          refresh={refresh}
        />
      )}
      {data && (
        <>
          {data.device_login_providers.length > 0 && !loginScope && (
            <p className="runtime-account-note muted">
              {t("runtimeAccounts.writeRequired")}
            </p>
          )}
          {data.accounts.map((slot) => (
            <div className="runtime-account-slot" key={slot.slot_id}>
              <div className="row between operation-wrap">
                <strong>
                  <bdi>{slotName(slot, t("runtimeAccounts.defaultSlot"))}</bdi>
                </strong>
                <ObservedAt at={slot.observed_at} />
              </div>
              <Usage usage={slot.usage} />
            </div>
          ))}
          {data.reporting === "enabled" && !data.accounts.length && (
            <p className="runtime-account-note muted">
              {t("runtimeAccounts.noSlots")}
            </p>
          )}
        </>
      )}
      <NativeHelp
        harnesses={runtimes}
        aliases={data?.accounts.some((slot) => slot.selectable) ?? false}
      />
    </SettingsCard>
  );
}

// A time-bound request ID keeps an old operation from becoming a new login
// after Core has pruned its idempotency record.
function deviceOperationId() {
  const bytes = crypto.getRandomValues(new Uint8Array(16));
  const time = Date.now();
  const data = new DataView(bytes.buffer);
  data.setUint32(0, Math.floor(time / 0x10000));
  data.setUint16(4, time % 0x10000);
  bytes[6] = ((bytes[6] ?? 0) & 0x0f) | 0x70;
  bytes[8] = ((bytes[8] ?? 0) & 0x3f) | 0x80;
  const hex = Array.from(bytes, (b) => b.toString(16).padStart(2, "0")).join(
    "",
  );
  return `${hex.slice(0, 8)}-${hex.slice(8, 12)}-${hex.slice(12, 16)}-${hex.slice(16, 20)}-${hex.slice(20)}`;
}

function devicePage(challenge: Schema<"RuntimeDeviceChallenge">) {
  switch (challenge.page) {
    case "codex":
      return "https://auth.openai.com/codex/device";
    case "kimi_china":
      return `https://www.kimi.com/code/authorize_device?${new URLSearchParams({ user_code: challenge.user_code })}`;
    case "kimi_global":
      return `https://www.kimi.ai/code/authorize_device?${new URLSearchParams({ user_code: challenge.user_code })}`;
  }
}

function DeviceLogin({
  binding,
  account,
  providers,
  refresh,
}: {
  binding: BindingPath;
  account: string;
  providers: LoginProvider[];
  refresh: () => void;
}) {
  const { t } = useLocale();
  const { org, workspace, machine } = binding;
  const [state, setState] = useState<DeviceLoginState>({});
  const session = useRef<DeviceLoginSession>(null);
  useEffect(() => {
    const proof = sessionProof(account, { org, workspace });
    const controller = new DeviceLoginSession(
      async (action, operation, signal, provider = "codex") => {
        const options = {
          params: { path: { org, workspace, machine, operation } },
          headers: proof(),
          signal,
        };
        const result =
          action === "start"
            ? await api.POST(loginRoute, { ...options, body: { provider } })
            : action === "cancel"
              ? await api.DELETE(loginRoute, options)
              : await api.PUT(loginRoute, options);
        proof();
        return required(result);
      },
      (failure) =>
        failure instanceof ApiError
          ? failure.status >= 400 && failure.status < 500
          : failure instanceof DOMException && failure.name === "AbortError",
      setState,
      refresh,
    );
    session.current = controller;
    return () => {
      controller.dispose();
      session.current = null;
    };
  }, [account, org, workspace, machine, refresh]);

  const { record, error, verifying, action } = state;
  const active = loginActive(state);
  const link =
    record?.challenge && active && !action && !verifying
      ? record.challenge
      : undefined;
  if (!providers.length && !active && !record && !error) return null;
  return (
    <div className="runtime-account-login stack">
      {link && (
        <div className="runtime-device-challenge stack">
          <p>{t("runtimeAccounts.deviceInstructions")}</p>
          <code dir="ltr">{link.user_code}</code>
          <a
            className="button button--primary button--md"
            href={devicePage(link)}
            target="_blank"
            rel="noreferrer"
          >
            {t("runtimeAccounts.openDevice")}
          </a>
        </div>
      )}
      {(active || record) && (
        <p className="muted" role="status">
          {t(
            verifying
              ? "runtimeAccounts.login.verifying"
              : `runtimeAccounts.login.${record?.status ?? "pending"}`,
          )}
        </p>
      )}
      <ErrorState error={error} />
      <div className="row operation-wrap">
        {active ? (
          <Button
            pending={action === "cancel"}
            disabled={action === "start"}
            onClick={() => void session.current?.cancel()}
          >
            {t("runtimeAccounts.cancel")}
          </Button>
        ) : (
          providers.map((provider) => (
            <Button
              key={provider}
              variant={providers.length === 1 ? "primary" : "secondary"}
              onClick={() =>
                void session.current?.start(deviceOperationId(), provider)
              }
            >
              {t("runtimeAccounts.addAccount", {
                provider: accountProviderName(provider),
              })}
            </Button>
          ))
        )}
      </div>
    </div>
  );
}
