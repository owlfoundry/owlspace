import { useQuery } from "@tanstack/react-query";
import { personalFileUsageOptions } from "../../api/files";
import { formatBytes } from "../../api/format";
import { readable } from "../../api/workspace";
import { ErrorState, Pill, SettingRow, Skeleton } from "../../components/ui";
import { useLocale } from "../../i18n/provider";
import type { Org } from "../../routes";

export function PersonalStoragePreference({ org }: { org: Org }) {
  const { locale, t } = useLocale();
  const query = useQuery({
    ...personalFileUsageOptions(org.organization_id),
    enabled: org.role !== "viewer",
  });
  if (org.role === "viewer") return null;
  const usage = readable(query);
  const limit = usage?.limit;
  const overQuota = limit != null && limit > 0 && (usage?.used ?? 0) > limit;
  const poolTotal = usage ? usage.used + usage.reserved : 0;
  return (
    <>
      <SettingRow
        label={t("storage.personalTitle")}
        hint={
          usage &&
          (limit === 0
            ? t("storage.personalDisabledHint")
            : limit == null
              ? t("storage.personalUnlimitedHint")
              : t("storage.personalLimitHint", {
                  limit: formatBytes(limit, locale),
                }))
        }
      >
        {query.isPending && <Skeleton label={t("storage.loading")} />}
        {usage && (
          <div className="storage-metric-cell">
            <span className="mono storage-metric-value">
              {limit != null && limit > 0
                ? `${formatBytes(usage.used, locale)} / ${formatBytes(limit, locale)}`
                : formatBytes(usage.used, locale)}
            </span>
            {usage.reserved > 0 && (
              <small className="muted mono">
                {t("storage.reservedCount", {
                  reserved: formatBytes(usage.reserved, locale),
                })}
              </small>
            )}
            {overQuota && <Pill tone="warning">{t("storage.overQuota")}</Pill>}
            {limit != null && limit > 0 && (
              <progress
                className="storage-meter"
                value={Math.min(poolTotal, limit)}
                max={limit}
              />
            )}
          </div>
        )}
      </SettingRow>
      <ErrorState error={query.error} again={() => void query.refetch()} />
    </>
  );
}
