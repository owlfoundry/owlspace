import type { Schema } from "./session";

export function cloudWorkspaceSelection(
  workspaceScope: Schema<"CloudWorkspaceScope">,
  selected: readonly string[],
): Required<
  Pick<Schema<"CloudConnectionCreate">, "workspace_scope" | "workspace_ids">
> {
  return {
    workspace_scope: workspaceScope,
    workspace_ids: workspaceScope === "all_workspaces" ? [] : [...selected],
  };
}
