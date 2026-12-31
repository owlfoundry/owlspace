import type { Schema } from "../api/session";
import type { Org, Workspace } from "../routes";

type Surface = Schema<"ExtensionSurface">;
type Badge = Schema<"OrganizationBadge">;
export type SurfaceLink = Surface & { key: string };
type BadgeTone = "neutral" | "accent" | "warning";
export type ResolvedOrganizationBadge = {
  organizationId: string;
  label: string;
  tone: BadgeTone;
  action?: { label: string; href: string };
};

export function badgeTone(tone: string | null | undefined): BadgeTone {
  return tone === "accent" || tone === "warning" ? tone : "neutral";
}

export function organizationBadges(
  badges: readonly Badge[] | null | undefined,
  organizations: readonly Pick<Org, "organization_id">[],
  origin = location.origin,
): Map<string, ResolvedOrganizationBadge> {
  const result = new Map<string, ResolvedOrganizationBadge>();
  if (!badges?.length || !organizations.length) return result;
  const visible = new Set(organizations.map((org) => org.organization_id));
  for (const badge of badges) {
    const label = badge.label.trim();
    if (
      !label ||
      !visible.has(badge.organization_id) ||
      result.has(badge.organization_id)
    )
      continue;
    const actionLabel = badge.action_label?.trim();
    const actionHref = actionLabel
      ? sameOriginPath(badge.action_href, origin)
      : null;
    result.set(badge.organization_id, {
      organizationId: badge.organization_id,
      label,
      tone: badgeTone(badge.tone),
      ...(actionLabel && actionHref
        ? { action: { label: actionLabel, href: actionHref } }
        : {}),
    });
  }
  return result;
}

export function sameOriginPath(
  href: string | null | undefined,
  origin = location.origin,
) {
  if (
    !href?.startsWith("/") ||
    href.startsWith("//") ||
    href.includes("\\") ||
    [...href].some(
      (char) => char.charCodeAt(0) <= 32 || char.charCodeAt(0) === 127,
    )
  )
    return null;
  const url = new URL(href, origin);
  return url.origin === origin ? url.href : null;
}

/** The extension provider supplies only descriptors authorized for the caller. */
function organizationSurface(
  surface: Surface,
  scopeId: string,
  origin: string,
) {
  return (
    surface.scope === "organization" &&
    surface.scope_id === scopeId &&
    sameOriginPath(surface.href, origin)
  );
}

export function surfaceContextAction(
  surfaces: readonly Surface[] | undefined,
  scopeId: string,
  context: string,
  origin = location.origin,
) {
  for (const surface of surfaces ?? []) {
    if (!organizationSurface(surface, scopeId, origin)) continue;
    for (const action of surface.context_actions ?? []) {
      if (action.context !== context) continue;
      const href = sameOriginPath(action.href, origin);
      const label = action.label.trim();
      if (href && label) return { href, label };
    }
  }
}

export function authorizedManagementPath(
  surfaces: readonly Surface[] | undefined,
  scopeId: string,
  manageUrl: string | null | undefined,
  origin = location.origin,
) {
  const href = sameOriginPath(manageUrl, origin);
  if (!href) return;
  const { pathname } = new URL(href);
  // Match route segments, excluding encodings that a server may decode differently.
  if (pathname.includes("%") || pathname.includes("//")) return;
  for (const surface of surfaces ?? []) {
    const target = organizationSurface(surface, scopeId, origin);
    if (!target) continue;
    const base = new URL(target).pathname.replace(/\/+$/, "");
    if (base && (pathname === base || pathname.startsWith(`${base}/`)))
      return href;
  }
}

export function surfaceLinks(
  surfaces: readonly Surface[],
  origin = location.origin,
): SurfaceLink[] {
  const links = new Map<string, SurfaceLink>();
  for (const surface of surfaces) {
    const href = sameOriginPath(surface.href, origin);
    if (!href) continue;
    const key = JSON.stringify([
      surface.surface_id,
      surface.scope,
      surface.scope_id ?? null,
      surface.slot,
    ]);
    if (!links.has(key)) links.set(key, { ...surface, href, key });
  }
  return [...links.values()];
}

export const accountSurfaces = (links: readonly SurfaceLink[]) =>
  links.filter(
    ({ scope, scope_id }) => scope === "account" && scope_id == null,
  );

export const organizationSurfaces = (
  links: readonly SurfaceLink[],
  org: Pick<Org, "organization_id"> | undefined,
) =>
  org
    ? links.filter(
        ({ scope, scope_id }) =>
          scope === "organization" && scope_id === org.organization_id,
      )
    : [];

function dedupeSurfaceTargets(links: readonly SurfaceLink[]): SurfaceLink[] {
  const seen = new Set<string>();
  const unique: SurfaceLink[] = [];
  for (const link of links) {
    const targetKey = JSON.stringify([link.surface_id, link.href]);
    if (seen.has(targetKey)) continue;
    seen.add(targetKey);
    unique.push(link);
  }
  return unique;
}

export const organizationSidebarSurfaces = (
  links: readonly SurfaceLink[],
  org: Pick<Org, "organization_id"> | undefined,
) =>
  dedupeSurfaceTargets(
    organizationSurfaces(links, org).filter(
      ({ slot }) => slot === "sidebar" || slot === "navigation",
    ),
  );

export const organizationNavSurfaces = (
  links: readonly SurfaceLink[],
  org: Pick<Org, "organization_id"> | undefined,
) => dedupeSurfaceTargets(organizationSurfaces(links, org));

export function organizationManagementSurface(
  links: readonly SurfaceLink[],
  org: Pick<Org, "organization_id">,
  href: string | null | undefined,
) {
  const matches = organizationSurfaces(links, org).filter(
    (link) => link.href === href,
  );
  return (
    matches.find(
      ({ badge, badge_tone }) => badge_tone === "accent" && badge?.trim(),
    ) ?? matches[0]
  );
}

export function paletteSurfaces(
  links: readonly SurfaceLink[],
  org: Pick<Org, "organization_id"> | undefined,
  workspace: Pick<Workspace, "workspace_id"> | undefined,
) {
  const targets = new Map<string, SurfaceLink>();
  for (const link of links) {
    const { href, scope, scope_id } = link;
    const applicable =
      scope_id == null ||
      (scope === "organization" && scope_id === org?.organization_id) ||
      (scope === "workspace" && scope_id === workspace?.workspace_id);
    if (applicable && !targets.has(href)) targets.set(href, link);
  }
  return [...targets.values()];
}

export function resolveSurfaceOpen(
  id: string,
  surfaces: readonly Surface[],
  organizations: readonly Pick<Org, "organization_id" | "workspaces">[],
  basePath: string,
  origin = location.origin,
) {
  // Evaluate all descriptors before display deduplication; conflicting routes are ambiguous.
  const targets = new Set<string>();
  for (const { surface_id, scope, scope_id, href } of surfaces) {
    if (surface_id !== id) continue;
    const authorized =
      scope === "account"
        ? scope_id == null
        : scope === "organization"
          ? organizations.some((item) => item.organization_id === scope_id)
          : organizations.some((item) =>
              item.workspaces.some(
                (workspace) =>
                  workspace.workspace_id === scope_id &&
                  workspace.lifecycle !== "deleted",
              ),
            );
    if (!authorized) continue;
    const target = sameOriginPath(href, origin);
    if (!target) return null;
    const { pathname } = new URL(target);
    const openPath = `${basePath}open`;
    // Encoded paths can alias an open route after server/Router decoding.
    if (
      pathname.includes("%") ||
      pathname.includes("//") ||
      pathname.toLowerCase() === openPath.toLowerCase() ||
      pathname.toLowerCase().startsWith(`${openPath.toLowerCase()}/`)
    )
      return null;
    targets.add(target);
  }
  return targets.size === 1 ? ([...targets][0] ?? null) : null;
}
