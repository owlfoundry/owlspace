import { Icon } from "../components/ui";
import type { SurfaceLink } from "./extension-surfaces";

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
