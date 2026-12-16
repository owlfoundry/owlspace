import type { Schema } from "./session";

export function workspaceRoleFallback(
  access: Schema<"DefaultAccess">,
  explicit: Schema<"WorkspaceRole">,
  organizationRole?: Schema<"OrgRole">,
) {
  const effective =
    organizationRole === undefined
      ? "unknown"
      : organizationRole === "owner" || organizationRole === "admin"
        ? "admin"
        : access === "none"
          ? "none"
          : access === "read" || organizationRole === "viewer"
            ? "read"
            : "write";
  return {
    effective,
    increasesAccess:
      explicit === "viewer" &&
      access === "write" &&
      (effective === "write" || effective === "unknown"),
  } as const;
}
