import { useQuery } from "@tanstack/react-query";
import { attachmentUsageOptions } from "../../api/attachments";
import { formatBytes } from "../../api/format";
import { readable, type Scope } from "../../api/workspace";
import {
  Button,
  ErrorState,
  SettingRow,
  SettingsCard,
} from "../../components/ui";
import { useLocale } from "../../i18n/provider";
import {
  ChatFilesUsageRow,
  ManageUsageButton,
  formatDurationCompact,
  formatResourceUsage,
} from "./usage-presentation";

export function WorkspaceUsageSummary({ scope }: { scope: Scope }) {
  const { locale, t } = useLocale();
  const usageQuery = useQuery(attachmentUsageOptions(scope));
  const usage = readable(usageQuery);

  const retentionParts = usage
    ? [
        t("limits.automationRunRetention", {
          days: usage.automation_run_retention_days,
        }),
        t("limits.replayRetention", { days: usage.replay_retention_days }),
        ...(usage.audit_retention_days != null
          ? [t("limits.auditRetention", { days: usage.audit_retention_days })]
          : []),
      ]
    : [];

  return (
    <div
      className="settings-stack"
      aria-busy={usageQuery.isPending || undefined}
    >
      <ErrorState
        error={usageQuery.error}
        again={() => void usageQuery.refetch()}
      />
      {(usage || usageQuery.isPending) && (
        <SettingsCard
          title={t("limits.workspaceUsageTitle")}
          detail={t("limits.workspaceUsageDetail")}
          actions={
            <div className="row">
              <ManageUsageButton
                orgId={scope.org}
                manageUrl={usage?.manage_url}
              />
              <Button
                size="sm"
                pending={Boolean(usage) && usageQuery.isFetching}
                disabled={usageQuery.isPending}
                onClick={() => void usageQuery.refetch()}
              >
                {t("storage.refreshUsage")}
              </Button>
            </div>
          }
        >
          {usageQuery.isPending && !usage ? (
            <>
              <span className="sr-only" role="status">
                {t("limits.loadingUsage")}
              </span>
              {(
                [
                  "limits.spaceFiles",
                  "limits.chatFiles",
                  "limits.machinesAndAgents",
                  "limits.schedules",
                  "limits.eventTriggers",
                  "limits.retention",
                ] as const
              ).map((labelKey) => (
                <SettingRow key={labelKey} label={t(labelKey)}>
                  <span
                    className="mono storage-metric-value"
                    aria-hidden="true"
                  >
                    <span className="storage-skeleton-line storage-skeleton-line--value" />
                  </span>
                </SettingRow>
              ))}
            </>
          ) : usage ? (
            <>
              <SettingRow
                label={t("limits.spaceFiles")}
                hint={t("limits.maxFileSizeHint", {
                  size: formatBytes(
                    usage.space_files.max_file_size_bytes,
                    locale,
                  ),
                })}
              >
                <div className="storage-metric-cell">
                  <span className="mono storage-metric-value">
                    {usage.space_files.limit != null
                      ? `${formatBytes(usage.space_files.used, locale)} / ${formatBytes(usage.space_files.limit, locale)}`
                      : formatBytes(usage.space_files.used, locale)}
                  </span>
                  {usage.space_files.reserved > 0 && (
                    <small className="muted mono">
                      {t("storage.reservedCount", {
                        reserved: formatBytes(
                          usage.space_files.reserved,
                          locale,
                        ),
                      })}
                    </small>
                  )}
                  {usage.space_files.limit != null &&
                    usage.space_files.limit > 0 && (
                      <progress
                        className="storage-meter"
                        value={Math.min(
                          usage.space_files.used + usage.space_files.reserved,
                          usage.space_files.limit,
                        )}
                        max={usage.space_files.limit}
                      />
                    )}
                </div>
              </SettingRow>
              <ChatFilesUsageRow chat={usage.chat_files} />
              <SettingRow label={t("limits.machinesAndAgents")}>
                <span className="mono storage-metric-value">
                  {t("limits.machinesAgentsSummary", {
                    machines: usage.machines,
                    agents: usage.agents,
                  })}
                </span>
              </SettingRow>
              <SettingRow
                label={t("limits.schedules")}
                hint={t("limits.minScheduleInterval", {
                  interval: formatDurationCompact(
                    usage.min_schedule_interval_seconds,
                    t,
                  ),
                })}
              >
                <span className="mono storage-metric-value">
                  {formatResourceUsage(usage.schedules, t)}
                </span>
              </SettingRow>
              <SettingRow label={t("limits.eventTriggers")}>
                <span className="mono storage-metric-value">
                  {formatResourceUsage(usage.event_triggers, t)}
                </span>
              </SettingRow>
              <SettingRow label={t("limits.retention")}>
                <span className="mono storage-metric-value">
                  {retentionParts.join(" · ")}
                </span>
              </SettingRow>
            </>
          ) : null}
        </SettingsCard>
      )}
    </div>
  );
}
