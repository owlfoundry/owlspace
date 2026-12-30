import { accountKey } from "../api/query-keys.ts";
import { useQuery } from "@tanstack/react-query";
import { inboxCategories, pushState } from "../api/inbox-view";
import { changePush, hasPush, pushSupported } from "../api/push";
import { api, queryClient, required } from "../api/session";
import { readable } from "../api/workspace";
import {
  Dialog,
  ErrorState,
  Icon,
  SettingRow,
  SettingsCard,
  ToggleSwitch,
} from "../components/ui";
import { useAction } from "../components/ui/action";
import { useLocale } from "../i18n/provider";
import { isAppleMobile } from "../platform/platform";
import { useStandalone } from "../platform/window-mode";

const preferencesKey = (account: string) =>
  accountKey("notification-preferences", "preferences", { accountId: account });

export function InboxPreferences({
  account,
  vapid,
  close,
}: {
  account: string;
  vapid: string | null | undefined;
  close: () => void;
}) {
  const { t } = useLocale();
  const standalone = useStandalone();
  const needsHomeScreen = isAppleMobile() && !standalone;
  const supported = pushSupported();
  const status = useQuery({
    queryKey: accountKey("push", "subscription", { accountId: account }),
    queryFn: () => hasPush(account),
    enabled: !!vapid && supported && !needsHomeScreen,
  });
  const state = pushState({
    vapid: !!vapid,
    needsHomeScreen,
    supported,
    enabled: status.data,
  });
  const settings = useQuery({
    queryKey: preferencesKey(account),
    queryFn: async ({ signal }) =>
      required(
        await api.GET("/api/browser/notification-preferences", { signal }),
      ),
    enabled: state === "enabled",
  });
  const prefs = readable(settings);
  const action = useAction();
  return (
    <Dialog
      open
      close={close}
      title={t("inbox.settings")}
      dismissible={!action.pending}
      kind="compact"
    >
      <div className="inbox-preferences">
        <div className="inbox-push-status">
          <span className="inbox-push-mark">
            <Icon name="inbox" />
          </span>
          <strong>{t("inbox.reminders")}</strong>
          <span
            className="inbox-push-pill"
            data-enabled={state === "enabled" || undefined}
          >
            {t(`inbox.pushState.${state}`)}
          </span>
        </div>
        {vapid && supported && !needsHomeScreen && (
          <SettingRow label={t("inbox.push")}>
            <ToggleSwitch
              checked={state === "enabled"}
              disabled={action.pending || status.isPending}
              onChange={(event) => {
                const enabled = event.currentTarget.checked;
                void action.run(async () => {
                  await changePush(account, vapid, enabled);
                  await status.refetch({ throwOnError: true });
                });
              }}
            />
          </SettingRow>
        )}
        <SettingsCard
          title={t("inbox.pushCategories")}
          detail={t(
            state === "enabled"
              ? "inbox.reminderHelp"
              : state === "homeScreen"
                ? "inbox.pushHomeScreen"
                : state === "unsupported"
                  ? "inbox.pushUnsupported"
                  : state === "notConfigured"
                    ? "inbox.pushNotConfigured"
                    : "inbox.pushEnableHelp",
          )}
        >
          {state === "enabled" &&
            prefs &&
            inboxCategories.map((category) => {
              const key = `push_${category}` as const;
              return (
                <SettingRow key={category} label={t(`notice.${category}`)}>
                  <ToggleSwitch
                    checked={prefs[key]}
                    disabled={action.pending}
                    onChange={(event) => {
                      const checked = event.currentTarget.checked;
                      void action.run(async () => {
                        queryClient.setQueryData(
                          preferencesKey(account),
                          required(
                            await api.PATCH(
                              "/api/browser/notification-preferences",
                              { body: { [key]: checked } },
                            ),
                          ),
                        );
                      });
                    }}
                  />
                </SettingRow>
              );
            })}
        </SettingsCard>
        <ErrorState error={settings.error ?? status.error ?? action.error} />
      </div>
    </Dialog>
  );
}
