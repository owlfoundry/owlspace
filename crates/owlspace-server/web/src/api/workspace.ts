import { isAccessLossStatus } from "./inbox-selection";
import { ApiError, type Schema } from "./session";

export const workspaceApi =
  "/api/browser/organizations/{org}/workspaces/{workspace}";
export type Scope = { org: string; workspace: string };
export const workspaceKey = (
  scope: Scope,
  ...parts: (string | number | boolean | null)[]
) => ["workspace", scope.org, scope.workspace, ...parts] as const;
export const cardApi = `${workspaceApi}/cards/{card}` as const;
export const boardApi = `${workspaceApi}/boards/{board}` as const;
export const inboxApi = `${workspaceApi}/inbox` as const;
export const categories = [
  "backlog",
  "ready",
  "active",
  "review",
  "blocked",
  "done",
  "cancelled",
] as const satisfies readonly Schema<"ColumnCategory">[];
export const priorities = [
  "none",
  "low",
  "medium",
  "high",
  "urgent",
] as const satisfies readonly Schema<"Priority">[];
export const titleCase = (value: string) =>
  value.charAt(0).toUpperCase() + value.slice(1).replaceAll("_", " ");
export const accessLost = (error: unknown) =>
  error instanceof ApiError && isAccessLossStatus(error.status);
export const readable = <T>(query: { data: T | undefined; error: unknown }) =>
  accessLost(query.error) ? undefined : query.data;
