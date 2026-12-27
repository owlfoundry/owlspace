import { Icon, Pill } from "../components/ui";
import type {
  ResolvedOrganizationBadge,
  SurfaceLink,
} from "./extension-surfaces";

export function SurfaceActions({
  links,
  open,
  className = "button button--quiet button--sm",
}: {
  links: readonly SurfaceLink[];
  open: (_href: string) => void;
  className?: string;
}) {
  return links.map(({ key, label, href }) => (
    <button
      key={key}
      type="button"
      className={className}
      onClick={() => open(href)}
    >
      <Icon name="link" />
      <span dir="auto">{label}</span>
    </button>
  ));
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
