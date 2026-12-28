import { useQuery } from "@tanstack/react-query";
import { organizationUsageOptions } from "../api/files";
import { useCapabilities } from "../api/session";
import { readable } from "../api/workspace";
import { Pill, SettingRow } from "../components/ui";
import { useLocale } from "../i18n/provider";
import type { Org } from "../routes";
import {
  organizationBadges,
  organizationManagementSurface,
  organizationSurfaces,
  sameOriginPath,
  surfaceLinks,
} from "../shell/extension-surfaces";
import { SurfaceActionButton } from "../shell/SurfaceActions";

export function OrganizationPlanRow({ org }: { org: Org }) {
  const { t } = useLocale();
  const capabilities = useCapabilities(true).data;
  const badge = organizationBadges(capabilities?.organization_badges, [
    org,
  ]).get(org.organization_id);
  const links = organizationSurfaces(
    surfaceLinks(capabilities?.surfaces ?? []),
    org,
  );
  const canReadUsage = org.role === "owner" || org.role === "admin";
  const usage = readable(
    useQuery({
      ...organizationUsageOptions(org.organization_id),
      enabled: canReadUsage && !badge?.action && links.length > 0,
    }),
  );
  const surface = organizationManagementSurface(
    links,
    org,
    badge?.action?.href ?? sameOriginPath(usage?.manage_url),
  );
  const action = badge?.action ?? surface;
  if (!badge && !action) return null;
  const prompt = surface?.badge_tone === "accent" && surface.badge?.trim();
  return (
    <div className="settings-group organization-plan">
      <SettingRow
        label={
          <span className="row">
            {t("org.plan")}
            {badge && (
              <Pill tone={badge.tone}>
                <bdi>{badge.label}</bdi>
              </Pill>
            )}
            {prompt && (
              <Pill tone="accent">
                <bdi>{prompt}</bdi>
              </Pill>
            )}
          </span>
        }
      >
        {action && (
          <SurfaceActionButton
            href={action.href}
            label={action.label}
            emphasized={false}
          />
        )}
      </SettingRow>
    </div>
  );
}
