import type { Schema } from "../../api/session";
import { useLocale } from "../../i18n/provider";

export function AccountUsage({ usage }: { usage: Schema<"RuntimeUsage"> }) {
  const { t, locale } = useLocale();
  if (usage.status !== "available") return null;
  const percent = new Intl.NumberFormat(locale, {
    style: "percent",
    maximumFractionDigits: 1,
  });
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
        const remaining =
          window.used_percent == null
            ? null
            : (100 - window.used_percent) / 100;
        const reading =
          remaining == null
            ? t("runtimeAccounts.limitReached")
            : remaining > 0 && remaining < 0.001
              ? t("runtimeAccounts.lessRemaining", {
                  amount: percent.format(0.001),
                })
              : t("runtimeAccounts.remaining", {
                  amount: percent.format(remaining),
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
            <div className="row spread operation-wrap">
              <span>{description}</span>
              <strong>{reading}</strong>
            </div>
            {remaining != null && (
              <progress
                aria-label={description}
                aria-valuetext={reading}
                value={remaining}
                max={1}
              />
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
      {(usage.credits != null || usage.balance) && (
        <dl className="runtime-account-balances">
          {usage.balance && (
            <div>
              <dt>{t("runtimeAccounts.balance")}</dt>
              <dd>
                <bdi>
                  {usage.balance.amount} {usage.balance.currency}
                </bdi>
              </dd>
            </div>
          )}
          {usage.credits != null && (
            <div>
              <dt>{t("runtimeAccounts.credits")}</dt>
              <dd>
                <bdi>{usage.credits}</bdi>
              </dd>
            </div>
          )}
        </dl>
      )}
    </div>
  );
}

export function ObservedAt({ at }: { at: number }) {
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
