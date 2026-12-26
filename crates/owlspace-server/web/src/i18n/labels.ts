import type { Schema } from "../api/session";
import type { Key, Translate } from "./provider";
import { hasTranslationKey } from "./translate";

export const roleLabels = {
  viewer: "role.viewer",
  member: "role.member",
  admin: "role.admin",
  owner: "role.owner",
} satisfies Record<Schema<"OrgRole">, Key>;

export const priorityLabels = {
  none: "board.priority.none",
  low: "board.priority.low",
  medium: "board.priority.medium",
  high: "board.priority.high",
  urgent: "board.priority.urgent",
} satisfies Record<Schema<"Priority">, Key>;

/** Localize protocol codes without title-casing machine values into English. */
export function codeLabel(t: Translate, code: string) {
  const key = `display.${code}` as Extract<Key, `display.${string}`>;
  return t(hasTranslationKey(key) ? key : "display.unknown");
}
