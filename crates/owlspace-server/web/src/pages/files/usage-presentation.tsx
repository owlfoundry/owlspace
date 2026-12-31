import { formatBytes } from "../../api/format";
import { useCapabilities, type Schema } from "../../api/session";
import { SettingRow } from "../../components/ui";
import { useLocale, type Translate } from "../../i18n/provider";
import { authorizedManagementPath } from "../../shell/extension-surfaces";
import { SurfaceActionButton } from "../../shell/SurfaceActions";

export function formatResourceUsage(
  usage: Schema<"ResourceUsage">,
  t: Translate,
): string {
  return usage.limit != null
    ? `${usage.used} / ${usage.limit}`
    : `${usage.used} · ${t("storage.unlimited")}`;
}

export function formatDurationCompact(seconds: number, t: Translate): string {
  if (seconds >= 86400 && seconds % 86400 === 0) {
    return t("limits.daysValue", { count: seconds / 86400 });
  }
  if (seconds >= 3600 && seconds % 3600 === 0) {
    return t("limits.hoursValue", { count: seconds / 3600 });
  }
  if (seconds >= 60 && seconds % 60 === 0) {
    return t("limits.minutesValue", { count: seconds / 60 });
  }
  return t("limits.secondsValue", { count: seconds });
}

function formatChatPolicyHint(
  chat: Schema<"ChatFileUsage">,
  locale: "en" | "zh",
  t: Translate,
): string {
  const parts = [
    t("limits.chatOrgPoolHint", { limit: formatBytes(chat.limit, locale) }),
    t("limits.maxFileSizeHint", {
      size: formatBytes(chat.max_file_size_bytes, locale),
    }),
    t("limits.attachmentCapHint", { count: chat.attachment_cap }),
  ];
  if (chat.retention_seconds != null) {
    parts.push(
      t("limits.retentionHint", {
        duration: formatDurationCompact(chat.retention_seconds, t),
      }),
    );
  }
  return parts.join(" · ");
}

export function ChatFilesUsageRow({ chat }: { chat: Schema<"ChatFileUsage"> }) {
  const { locale, t } = useLocale();
  const visible = t("limits.visibleChatUsed", {
    used: formatBytes(chat.used, locale),
  });
  return (
    <SettingRow
      label={t("limits.chatFiles")}
      hint={formatChatPolicyHint(chat, locale, t)}
    >
      <span className="mono storage-metric-value">
        {chat.reserved > 0
          ? `${visible} · ${t("limits.myReservedCount", {
              reserved: formatBytes(chat.reserved, locale),
            })}`
          : visible}
      </span>
    </SettingRow>
  );
}

export function ManageUsageButton({
  orgId,
  manageUrl,
  emphasisLabel,
}: {
  orgId: string;
  manageUrl?: string | null | undefined;
  emphasisLabel?: string | undefined;
}) {
  const { t } = useLocale();
  const href = authorizedManagementPath(
    useCapabilities(true).data?.surfaces,
    orgId,
    manageUrl,
  );
  return (
    href && (
      <SurfaceActionButton
        href={href}
        label={emphasisLabel ?? t("limits.managePlan")}
        emphasized={emphasisLabel !== undefined}
      />
    )
  );
}
