import { uuid } from "../routes";

const avatarRoute = /^\/api\/browser\/accounts\/([^/]+)\/avatar$/;

/**
 * Accept only same-origin account avatar URLs served by this OwlSpace core.
 * Rejects external origins, protocol-relative URLs, data/blob URLs, and arbitrary paths.
 */
export function trustedAvatarUrl(
  value: string | null | undefined,
  origin = typeof location !== "undefined"
    ? location.origin
    : "https://local.invalid",
): string | null {
  if (
    !value ||
    !value.startsWith("/") ||
    value.startsWith("//") ||
    value.includes("\\") ||
    [...value].some(
      (character) =>
        character.charCodeAt(0) <= 32 || character.charCodeAt(0) === 127,
    )
  )
    return null;
  try {
    const parsed = new URL(value, origin);
    if (parsed.origin !== origin) return null;
    const match = avatarRoute.exec(parsed.pathname);
    if (!match?.[1] || !uuid.test(match[1])) return null;
    return `${parsed.pathname}${parsed.search}`;
  } catch {
    return null;
  }
}
