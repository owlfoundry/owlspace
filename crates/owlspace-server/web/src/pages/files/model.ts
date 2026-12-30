import { orgKey } from "../../api/query-keys.ts";
import { organizationUsageKey } from "../../api/files";
import { queryClient, type Schema } from "../../api/session";
import {
  spaceDriveQueryKey,
  type SpaceDriveTarget,
} from "../../api/space-files-model";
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

export const refreshSpaceDrive = (drive: SpaceDriveTarget) =>
  Promise.all([
    queryClient.invalidateQueries({
      queryKey: spaceDriveQueryKey(drive),
    }),
    drive.scope === "workspace"
      ? queryClient.invalidateQueries({
          queryKey: workspaceKey(
            { org: drive.org, workspace: drive.workspace },
            "files",
            "usage",
          ),
        })
      : undefined,
    drive.scope === "personal"
      ? queryClient.invalidateQueries({
          queryKey: orgKey(drive.org, "personal-file-usage", "usage"),
        })
      : undefined,
    queryClient.invalidateQueries({
      queryKey: organizationUsageKey(drive.org),
    }),
  ]);
