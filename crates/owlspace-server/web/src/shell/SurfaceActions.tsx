import { Button, Icon, Pill } from "../components/ui";
import {
  badgeTone,
  type ResolvedOrganizationBadge,
  type SurfaceLink,
} from "./extension-surfaces";

import { useLocalNavigation } from "./NavigationGuard";

export function SurfaceActionButton({
  href,
  label,
  emphasized,
}: {
  href: string;
  label: string;
  emphasized: boolean;
}) {
  const nav = useLocalNavigation();
  return (
    <Button
      size="sm"
      variant={emphasized ? "primary" : "secondary"}
      disabled={nav?.locked}
      onClick={() => {
        if (nav) nav.openExternal(href);
        else location.assign(href);
      }}
    >
      <bdi>{label}</bdi>
    </Button>
  );
}

export function SurfaceActions({
  links,
  open,
  className = "button button--quiet button--sm",
}: {
  links: readonly SurfaceLink[];
  open: (_href: string) => void;
  className?: string;
}) {
  return links.map(({ key, label, href, badge, badge_tone }) => {
    const text = badge?.trim();
    return (
      <button
        key={key}
        type="button"
        className={`${className} surface-action`}
        onClick={() => open(href)}
      >
        <Icon name="link" />
        <span className="surface-action-label" dir="auto">
          {label}
        </span>
        {text && (
          <Pill tone={badgeTone(badge_tone)}>
            <bdi>{text}</bdi>
          </Pill>
        )}
      </button>
    );
  });
}

export function OrganizationOptionLabel({
  name,
  badge,
}: {
  name: string;
  badge?: ResolvedOrganizationBadge | undefined;
}) {
  if (!badge) return name;
  return (
    <span className="org-badge-option">
      <bdi className="org-badge-option-name">{name}</bdi>
      <Pill tone={badge.tone}>{badge.label}</Pill>
    </span>
  );
}

export function OrganizationBadgeStrip({
  badge,
  navigation,
  open,
  showLabel = true,
}: {
  badge?: ResolvedOrganizationBadge | undefined;
  navigation: readonly SurfaceLink[];
  open: (_href: string) => void;
  showLabel?: boolean;
}) {
  if (!badge) return null;
  const { action } = badge;
  const showAction =
    action &&
    !navigation.some(
      ({ label, href }) => label === action.label && href === action.href,
    );
  if (!showLabel && !showAction) return null;
  return (
    <div className="org-badge-strip">
      {showLabel && <Pill tone={badge.tone}>{badge.label}</Pill>}
      {showAction && (
        <button
          type="button"
          className="org-badge-action"
          onClick={() => open(action.href)}
        >
          <span dir="auto">{action.label}</span>
        </button>
      )}
    </div>
  );
}
