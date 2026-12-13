import { useLocale } from "../../i18n/provider";
import { useQuery } from "@tanstack/react-query";
import { api, queryClient, required } from "../../api/session";
import { readable, workspaceKey, type Scope } from "../../api/workspace";
import {
  ErrorState,
  SettingRow,
  SettingsCard,
  ToggleSwitch,
} from "../../components/ui";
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
    queryFn: async ({ signal }) =>
      required(await api.GET(inheritApi, { params: { path: scope }, signal })),
  });
  const inheritance = readable(query);
  return (
    <SettingsCard
      title={t("webhooks.organizationDefaults")}
      detail={t(
        "workspaceInheritance.inheritOrganizationSubscriptionsInAdditionToWebhooks",
      )}
    >
      {inheritance && (
        <SettingRow
          label={t("workspaceInheritance.inheritOrganizationWebhooks")}
        >
          <ToggleSwitch
            checked={inheritance.inherit_org_webhooks}
            disabled={!writable || action.pending}
            onChange={({ target }) => {
              const inherit_org_webhooks = target.checked;
              void action.run(async () => {
                const result = await api.PUT(inheritApi, {
                  params: { path: scope },
                  body: {
                    expected: inheritance.inherit_org_webhooks,
                    inherit_org_webhooks,
                  },
                });
                if (result.response.status === 409) await query.refetch();
                queryClient.setQueryData(queryKey, required(result));
              });
            }}
          />
        </SettingRow>
      )}
      <ErrorState error={query.error ?? action.error} />
    </SettingsCard>
  );
}
