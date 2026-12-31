import { useQuery } from "@tanstack/react-query";
import { organizationUsageOptions } from "../../api/files";
import { formatBytes } from "../../api/format";
import { useCapabilities } from "../../api/session";
import { readable } from "../../api/workspace";
import { Pill, SettingRow, SettingsCard } from "../../components/ui";
import { OrganizationLimitAction } from "../../components/ui/Surface";
import { useLocale } from "../../i18n/provider";
import type { Org } from "../../routes";
import {
  organizationBadges,
  organizationManagementSurface,
  sameOriginPath,
  surfaceLinks,
} from "../../shell/extension-surfaces";
import {
  ChatFilesUsageRow,
  ManageUsageButton,
  formatResourceUsage,
} from "./usage-presentation";

export function OrganizationResourceUsage({ org }: { org: Org }) {
  const { locale, t } = useLocale();
  const usageQuery = useQuery(organizationUsageOptions(org.organization_id));
  const usage = readable(usageQuery);
  const capabilities = useCapabilities(true).data;
  const badge = organizationBadges(capabilities?.organization_badges, [
    org,
  ]).get(org.organization_id);
  const surface = organizationManagementSurface(
    surfaceLinks(capabilities?.surfaces ?? []).filter(
      ({ badge_tone }) => badge_tone === "accent",
    ),
    org,
    sameOriginPath(usage?.manage_url),
  );
  const emphasisLabel = surface
    ? surface.badge?.trim() || t("limits.manageOrganizationPlan")
    : undefined;
  if (!usage && !usageQuery.isPending) return null;

  const retentionParts = usage
    ? [
        t("limits.replayRetention", { days: usage.replay_retention_days }),
        ...(usage.audit_retention_days != null
          ? [t("limits.auditRetention", { days: usage.audit_retention_days })]
          : []),
      ]
    : [];

  return (
    <SettingsCard
      title={
        <span className="row">
          {t("limits.organizationUsageTitle")}
          {badge && (
            <Pill tone={badge.tone}>
              <bdi>{badge.label}</bdi>
            </Pill>
          )}
        </span>
      }
      detail={t("limits.organizationUsageDetail")}
      actions={
        <ManageUsageButton
          orgId={org.organization_id}
          manageUrl={usage?.manage_url}
          emphasisLabel={emphasisLabel}
        />
      }
    >
      {usageQuery.isPending && !usage ? (
        <div aria-busy="true">
          <span className="sr-only" role="status">
            {t("limits.loadingUsage")}
          </span>
          {(
            [
              "limits.seats",
              "limits.workspaces",
              "limits.machines",
              "limits.agents",
              "limits.automation",
              "limits.chatFiles",
              "limits.retentionAndMaxFile",
            ] as const
          ).map((labelKey) => (
            <SettingRow key={labelKey} label={t(labelKey)}>
              <span className="mono storage-metric-value" aria-hidden="true">
                <span className="storage-skeleton-line storage-skeleton-line--value" />
              </span>
            </SettingRow>
          ))}
        </div>
      ) : usage ? (
        <>
          <SettingRow label={t("limits.seats")}>
            <span className="mono storage-metric-value">
              {formatResourceUsage(usage.seats, t)}
            </span>
          </SettingRow>
          <SettingRow label={t("limits.workspaces")}>
            <span className="mono storage-metric-value">
              {formatResourceUsage(usage.workspaces, t)}
            </span>
            {usage.workspaces.limit != null &&
              usage.workspaces.used >= usage.workspaces.limit && (
                <OrganizationLimitAction
                  org={org.organization_id}
                  context="workspaces"
                  manageUrl={usage.manage_url}
                />
              )}
          </SettingRow>
          <SettingRow label={t("limits.machines")}>
            <span className="mono storage-metric-value">
              {formatResourceUsage(usage.machines, t)}
            </span>
          </SettingRow>
          <SettingRow label={t("limits.agents")}>
            <span className="mono storage-metric-value">
              {formatResourceUsage(usage.agents, t)}
            </span>
          </SettingRow>
          <SettingRow label={t("limits.automation")}>
            <span className="mono storage-metric-value">
              {t("limits.automationSummary", {
                schedules: usage.schedules,
                triggers: usage.event_triggers,
              })}
            </span>
          </SettingRow>
          <ChatFilesUsageRow chat={usage.chat_files} />
          <SettingRow
            label={t("limits.retentionAndMaxFile")}
            hint={t("limits.maxSpaceFileSizeHint", {
              size: formatBytes(usage.space_files.max_file_size_bytes, locale),
            })}
          >
            <span className="mono storage-metric-value">
              {retentionParts.join(" · ")}
            </span>
          </SettingRow>
        </>
      ) : null}
    </SettingsCard>
  );
}
