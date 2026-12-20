import { useQuery } from "@tanstack/react-query";
import {
  api,
  checkApiResult,
  required,
  sessionProof,
  type Schema,
} from "../../api/session";
import { readable } from "../../api/workspace";
import { workspaceKey } from "../../api/workspace-cache";
import {
  ErrorState,
  SettingRow,
  SettingsCard,
  Skeleton,
  ToggleSwitch,
} from "../../components/ui";
import { useAction } from "../../components/ui/action";
import { useLocale } from "../../i18n/provider";
import { AccountUsage, ObservedAt } from "./AccountUsage";
import type { AgentPath } from "./Runtime";
import { RuntimeAccountPolicy } from "./RuntimeAccountPolicy";
import {
  accountProviderName,
  accountQuery,
  managedProviders,
} from "./runtime-account-data";

const usageRoute =
  "/api/browser/organizations/{org}/workspaces/{workspace}/machines/{machine}/agents/{agent}/runtime-usage";
const selectionRoute =
  "/api/browser/organizations/{org}/workspaces/{workspace}/machines/{machine}/agents/{agent}/runtime-account";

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
  const provider = harness ? managedProviders[harness] : undefined;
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
  const data = readable(usage);
  const directory = owner && accounts.isSuccess ? accounts.data : undefined;
  const showPolicy =
    owner &&
    !!data?.policy &&
    (provider || data.policy.choice.mode === "managed");
  const showUsage =
    !showPolicy || data.policy?.choice.mode === "native_default";
  const proof = sessionProof(account, {
    org: path.org,
    workspace: path.workspace,
  });
  const share = (share_runtime_usage: boolean) =>
    action.run(async () => {
      checkApiResult(
        await api.PUT(usageRoute, {
          params: { path },
          headers: proof(),
          body: { share_runtime_usage },
        }),
      );
      await usage.refetch();
    });

  return (
    <SettingsCard
      title={t(
        showPolicy
          ? "runtimeAccounts.agentPolicyTitle"
          : "runtimeAccounts.agentTitle",
      )}
    >
      {(usage.isPending || (owner && accounts.isPending)) && (
        <Skeleton label={t("runtimeAccounts.loading")} />
      )}
      <ErrorState
        error={usage.error ?? (owner ? accounts.error : null) ?? action.error}
        again={() => {
          void usage.refetch();
          if (owner) void accounts.refetch();
        }}
      />
      {showPolicy && data.policy && (
        <RuntimeAccountPolicy
          key={`${account}:${path.org}:${path.workspace}:${path.machine}:${path.agent}`}
          policy={data.policy}
          provider={provider}
          directory={directory}
          applied={usage.isSuccess ? data.applied_slot_id : undefined}
          edit={edit}
          save={async (body: Schema<"SetRuntimeAccountPolicy">) => {
            checkApiResult(
              await api.PUT(selectionRoute, {
                params: { path },
                headers: proof(),
                body,
              }),
            );
            proof();
          }}
          refresh={async () => {
            await Promise.all([usage.refetch(), accounts.refetch()]);
          }}
        />
      )}
      {showPolicy && directory && directory.reporting !== "enabled" && (
        <p className="runtime-account-section muted" role="status">
          {t(`runtimeAccounts.reporting.${directory.reporting}`)}
        </p>
      )}
      {showUsage && data?.account && (
        <div className="runtime-account-section">
          <div className="row spread operation-wrap">
            <strong>{accountProviderName(data.account.provider)}</strong>
            <ObservedAt at={data.account.observed_at} />
          </div>
          <p className="muted">{t("runtimeAccounts.sharedPool")}</p>
          <AccountUsage usage={data.account.usage} />
        </div>
      )}
      {showUsage && data && !data.account && (
        <p className="runtime-account-section muted">
          {t("runtimeAccounts.noLink")}
        </p>
      )}
      {owner && data?.share_runtime_usage != null && (
        <SettingRow
          label={t("runtimeAccounts.share")}
          hint={t("runtimeAccounts.shareHint")}
        >
          <ToggleSwitch
            checked={data.share_runtime_usage}
            disabled={!edit || action.pending}
            onChange={(event) => void share(event.currentTarget.checked)}
          />
        </SettingRow>
      )}
    </SettingsCard>
  );
}
