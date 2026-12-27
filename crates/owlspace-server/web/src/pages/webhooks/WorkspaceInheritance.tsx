import { useLocale } from "../../i18n/provider";
import { useQuery } from "@tanstack/react-query";
import {
  api,
  identityEpoch,
  queryClient,
  required,
  type Schema,
} from "../../api/session";
import { readable, workspaceKey, type Scope } from "../../api/workspace";
import { ErrorState, SettingRow, ToggleSwitch } from "../../components/ui";
import { useAction } from "../../components/ui/action";
import { inheritApi } from "./model";

export function WorkspaceInheritance({
  scope,
  writable,
}: {
  scope: Scope;
  writable: boolean;
}) {
  const { t } = useLocale();
  const action = useAction();
  const queryKey = workspaceKey(scope, "webhooks", "inheritance");
  const query = useQuery({
    queryKey,
    meta: { clearOnAccessLoss: true },
    queryFn: async ({ signal }) =>
      required(await api.GET(inheritApi, { params: { path: scope }, signal })),
  });
  const inheritance = readable(query);
  return (
    <div className="settings-group webhook-inheritance">
      {inheritance && (
        <SettingRow
          label={t("workspaceInheritance.inheritOrganizationWebhooks")}
          hint={t(
            "workspaceInheritance.inheritOrganizationSubscriptionsInAdditionToWebhooks",
          )}
        >
          <ToggleSwitch
            checked={inheritance.inherit_org_webhooks}
            disabled={!writable || action.pending}
            onChange={({ target }) => {
              const inherit_org_webhooks = target.checked;
              const targetQuery = queryClient.getQueryCache().find({
                queryKey,
                exact: true,
              });
              const startIdentity = identityEpoch();
              const isSameOwner = () =>
                identityEpoch() === startIdentity &&
                targetQuery !== undefined &&
                queryClient.getQueryCache().find({ queryKey, exact: true }) ===
                  targetQuery &&
                targetQuery.state.data !== undefined;
              void action.run(async () => {
                const result = await api.PUT(inheritApi, {
                  params: { path: scope },
                  body: {
                    expected: inheritance.inherit_org_webhooks,
                    inherit_org_webhooks,
                  },
                });
                if (!isSameOwner()) return;
                if (result.response.status === 409) {
                  await query.refetch();
                }
                const saved = required(result);
                await queryClient.cancelQueries({ queryKey, exact: true });
                if (!isSameOwner()) return;
                queryClient.setQueryData<Schema<"WebhookInheritance">>(
                  queryKey,
                  (prev) => (prev ? saved : prev),
                );
              });
            }}
          />
        </SettingRow>
      )}
      <ErrorState error={query.error ?? action.error} />
    </div>
  );
}
