import { useQuery } from "@tanstack/react-query";
import {
  useInteractivePollInterval,
  useResumeAfterIdlePoll,
} from "../../api/polling-activity";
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
  RUNTIME_ACCOUNT_POLL_MS,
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
  offline,
}: {
  path: AgentPath;
  account: string;
  owner: boolean;
  edit: boolean;
  harness: string | null | undefined;
  offline: boolean;
}) {
  const { t } = useLocale();
  const provider = harness ? managedProviders.get(harness) : undefined;
  const action = useAction();
  const pollInterval = useInteractivePollInterval(RUNTIME_ACCOUNT_POLL_MS);
  const pollActive = pollInterval !== false;
  const usage = useQuery({
    queryKey: workspaceKey(path, "fleet", "runtime-usage", {
      machineId: path.machine,
      agentId: path.agent,
      accountId: account,
    }),
    queryFn: async ({ signal }) =>
      required(await api.GET(usageRoute, { params: { path }, signal })),
    meta: { clearOnAccessLoss: true },
    refetchInterval: pollInterval,
    refetchOnWindowFocus: false,
    gcTime: 0,
  });
  const accounts = useQuery({
    ...accountQuery(
      { org: path.org, machine: path.machine },
      account,
      pollInterval,
    ),
    enabled: owner,
  });
  useResumeAfterIdlePoll(
    pollActive,
    true,
    usage.dataUpdatedAt,
    RUNTIME_ACCOUNT_POLL_MS,
    usage.refetch,
  );
  useResumeAfterIdlePoll(
    pollActive,
    owner,
    accounts.dataUpdatedAt,
    RUNTIME_ACCOUNT_POLL_MS,
    accounts.refetch,
  );
  const data = readable(usage);
  const directory =
    owner && accounts.isSuccess && accounts.fetchStatus !== "paused"
      ? accounts.data
      : undefined;
  const policy = owner ? data?.policy : undefined;
  const verifiedUsage =
    !offline && usage.isSuccess && usage.fetchStatus !== "paused"
      ? data
      : undefined;
  const linkedAccount = verifiedUsage?.account;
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

  if (data && !policy && !data.account && !owner) return null;
  return (
    <SettingsCard title={t("runtimeAccounts.agentTitle")}>
      {usage.isPending && <Skeleton label={t("runtimeAccounts.loading")} />}
      <ErrorState
        error={usage.error ?? (owner ? accounts.error : null) ?? action.error}
        again={() => {
          void usage.refetch();
          if (owner) void accounts.refetch();
        }}
      />
      {policy && (
        <RuntimeAccountPolicy
          key={`${account}:${path.org}:${path.workspace}:${path.machine}:${path.agent}`}
          policy={policy}
          provider={provider}
          directory={directory}
          applied={verifiedUsage?.applied_slot_id}
          account={linkedAccount}
          offline={offline}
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
      {!policy && linkedAccount && (
        <div className="runtime-account-section">
          <strong>{accountProviderName(linkedAccount.provider)}</strong>
          {linkedAccount.usage.status === "expired" ? (
            <p className="muted">
              {t("runtimeAccounts.expired")}{" "}
              <ObservedAt at={linkedAccount.observed_at} />
            </p>
          ) : (
            <AccountUsage usage={linkedAccount.usage} />
          )}
        </div>
      )}
      {owner && data?.share_runtime_usage != null && (
        <SettingRow label={t("runtimeAccounts.share")}>
          <ToggleSwitch
            checked={data.share_runtime_usage}
            aria-label={t("runtimeAccounts.share")}
            disabled={!edit || action.pending}
            onChange={(event) => void share(event.currentTarget.checked)}
          />
        </SettingRow>
      )}
    </SettingsCard>
  );
}
