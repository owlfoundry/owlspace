import { queryClient, type Schema } from "../../api/session";
import { workspaceKey, type Scope } from "../../api/workspace";
import { chatFilesAccess, isChatFilesQuery } from "../../api/workspace-cache";

export type Attachment = Schema<"Attachment">;

export const refreshFiles = (scope: Scope) =>
  Promise.all([
    chatFilesAccess(queryClient, scope).refresh(),
    queryClient.invalidateQueries({
      queryKey: workspaceKey(scope, "files"),
      predicate: ({ queryKey }) => !isChatFilesQuery(queryKey, scope),
    }),
  ]);
