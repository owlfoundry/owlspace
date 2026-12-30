import { orgKey } from "./query-keys.ts";
import { queryOptions } from "@tanstack/react-query";
import {
  downloadTicket,
  streamingChecksum,
  uploadAttachmentBytes,
} from "./attachments";
import {
  ApiError,
  api,
  checkApiResult,
  required,
  sessionProof,
  type Schema,
} from "./session";
import {
  spaceDriveAuthorityScope,
  type SpaceDriveTarget,
} from "./space-files-model";
import { workspaceApi, type Scope } from "./workspace";

export const spaceFilesApi = `${workspaceApi}/space-files` as const;
const workspaceIntentApi = `${spaceFilesApi}/upload-intents` as const;
const orgSpaceFilesApi =
  "/api/browser/organizations/{org}/space-files" as const;
const orgIntentApi = `${orgSpaceFilesApi}/upload-intents` as const;

function asDrive(target: SpaceDriveTarget | Scope): SpaceDriveTarget {
  return "scope" in target
    ? target
    : { scope: "workspace", org: target.org, workspace: target.workspace };
}

export async function listSpaceFiles(
  target: SpaceDriveTarget | Scope,
  after?: string,
  signal?: AbortSignal,
  prefix?: string,
) {
  const drive = asDrive(target);
  if (drive.scope === "workspace") {
    return required(
      await api.GET(spaceFilesApi, {
        params: {
          path: { org: drive.org, workspace: drive.workspace },
          query: { ...(after && { after }), ...(prefix && { prefix }) },
        },
        ...(signal ? { signal } : {}),
      }),
    );
  }
  return required(
    await api.GET(orgSpaceFilesApi, {
      params: {
        path: { org: drive.org },
        query: {
          scope: drive.scope,
          ...(after && { after }),
          ...(prefix && { prefix }),
        },
      },
      ...(signal ? { signal } : {}),
    }),
  );
}

export async function listFolderFiles(
  target: SpaceDriveTarget | Scope,
  folder: string,
  maximum: number,
  signal?: AbortSignal,
) {
  const files: Schema<"SpaceFilePath">[] = [];
  let after: string | undefined;
  do {
    const page = await listSpaceFiles(target, after, signal, `${folder}/`);
    files.push(...page.paths);
    if (files.length > maximum) return undefined;
    after = page.next_after ?? undefined;
  } while (after);
  return files;
}

export async function spaceFileManifest(
  target: SpaceDriveTarget | Scope,
  paths: string[],
  signal?: AbortSignal,
) {
  const drive = asDrive(target);
  const body = { paths };
  const request = { body, ...(signal && { signal }) };
  return required(
    drive.scope === "workspace"
      ? await api.POST(`${spaceFilesApi}/manifest`, {
          ...request,
          params: { path: { org: drive.org, workspace: drive.workspace } },
        })
      : await api.POST(`${orgSpaceFilesApi}/manifest`, {
          ...request,
          params: { path: { org: drive.org }, query: { scope: drive.scope } },
        }),
  );
}

export async function issueDownloadBatch(
  target: SpaceDriveTarget | Scope,
  files: Schema<"SpaceFileVersionRef">[],
  signal: AbortSignal,
) {
  const drive = asDrive(target);
  const request = { body: { files }, signal };
  const response =
    drive.scope === "workspace"
      ? await api.POST(`${spaceFilesApi}/download-batch`, {
          ...request,
          params: { path: { org: drive.org, workspace: drive.workspace } },
        })
      : await api.POST(`${orgSpaceFilesApi}/download-batch`, {
          ...request,
          params: { path: { org: drive.org }, query: { scope: drive.scope } },
        });
  if (response.response.status === 429) {
    const wait = Number(response.response.headers.get("Retry-After")) || 60;
    await new Promise<void>((resolve, reject) => {
      const abort = () => {
        clearTimeout(timer);
        reject(signal.reason);
      };
      const timer = setTimeout(
        () => {
          signal.removeEventListener("abort", abort);
          resolve();
        },
        Math.min(60, Math.max(1, wait)) * 1000,
      );
      signal.addEventListener("abort", abort, { once: true });
      if (signal.aborted) abort();
    });
    return required(
      drive.scope === "workspace"
        ? await api.POST(`${spaceFilesApi}/download-batch`, {
            ...request,
            params: { path: { org: drive.org, workspace: drive.workspace } },
          })
        : await api.POST(`${orgSpaceFilesApi}/download-batch`, {
            ...request,
            params: { path: { org: drive.org }, query: { scope: drive.scope } },
          }),
    );
  }
  return required(response);
}

export async function getSpaceFile(
  target: SpaceDriveTarget | Scope,
  path_id: string,
  signal?: AbortSignal,
) {
  const drive = asDrive(target);
  if (drive.scope === "workspace") {
    return required(
      await api.GET(`${spaceFilesApi}/{path_id}`, {
        params: {
          path: { org: drive.org, workspace: drive.workspace, path_id },
        },
        ...(signal ? { signal } : {}),
      }),
    );
  }
  return required(
    await api.GET(`${orgSpaceFilesApi}/{path_id}`, {
      params: {
        path: { org: drive.org, path_id },
        query: { scope: drive.scope },
      },
      ...(signal ? { signal } : {}),
    }),
  );
}

export async function spaceFileAtPath(
  target: SpaceDriveTarget | Scope,
  path: string,
) {
  const drive = asDrive(target);
  const result =
    drive.scope === "workspace"
      ? await api.GET(`${spaceFilesApi}/by-path`, {
          params: {
            path: { org: drive.org, workspace: drive.workspace },
            query: { path },
          },
        })
      : await api.GET(`${orgSpaceFilesApi}/by-path`, {
          params: {
            path: { org: drive.org },
            query: { scope: drive.scope, path },
          },
        });
  return result.response.status === 404 ? null : required(result);
}

export async function fileRevision(
  target: SpaceDriveTarget | Scope,
  path: string,
) {
  return (await spaceFileAtPath(target, path))?.revision ?? 0;
}

export type FileUploadAttempt = { operationId: string; intentId?: string };

export async function publishFile(
  target: SpaceDriveTarget | Scope,
  account: string,
  path: string,
  expected_revision: number,
  file: File,
  attempt: FileUploadAttempt,
  options?: {
    signal: AbortSignal;
    hashProgress?: (_bytes: number) => void;
    uploading?: () => void;
  },
) {
  const drive = asDrive(target);
  const proof = sessionProof(account, spaceDriveAuthorityScope(drive));
  const signal = options?.signal;
  const transport = signal ? { signal } : {};
  const publish = async (intentId: string) => {
    proof();
    try {
      return required(
        drive.scope === "workspace"
          ? await api.POST(`${workspaceIntentApi}/{intent_id}/publish`, {
              params: {
                path: {
                  org: drive.org,
                  workspace: drive.workspace,
                  intent_id: intentId,
                },
              },
            })
          : await api.POST(`${orgIntentApi}/{intent_id}/publish`, {
              params: {
                path: { org: drive.org, intent_id: intentId },
                query: { scope: drive.scope },
              },
            }),
      );
    } catch (error) {
      if (error instanceof ApiError && error.status < 500) {
        await cancelIntent(intentId);
        resetAttempt();
      }
      throw error;
    }
  };
  const resetAttempt = () => {
    delete attempt.intentId;
    attempt.operationId = crypto.randomUUID();
  };
  const cancelIntent = async (intentId: string) => {
    try {
      proof();
      if (drive.scope === "workspace") {
        await api.DELETE(`${workspaceIntentApi}/{intent_id}`, {
          params: {
            path: {
              org: drive.org,
              workspace: drive.workspace,
              intent_id: intentId,
            },
          },
        });
      } else {
        await api.DELETE(`${orgIntentApi}/{intent_id}`, {
          params: {
            path: { org: drive.org, intent_id: intentId },
            query: { scope: drive.scope },
          },
        });
      }
    } catch {
      /* Abandoned reservations expire on the server. */
    }
  };
  signal?.throwIfAborted();
  if (attempt.intentId) return publish(attempt.intentId);
  const sha256 = await streamingChecksum(file, signal, options?.hashProgress);
  proof();
  signal?.throwIfAborted();
  const body = {
    path,
    expected_revision,
    operation_id: attempt.operationId,
    sha256,
    content_type: file.type || "application/octet-stream",
    declared_size_bytes: file.size,
  };
  const intent = required(
    drive.scope === "workspace"
      ? await api.POST(workspaceIntentApi, {
          params: { path: { org: drive.org, workspace: drive.workspace } },
          body,
        })
      : await api.POST(orgIntentApi, {
          params: { path: { org: drive.org }, query: { scope: drive.scope } },
          body,
        }),
  );
  try {
    options?.uploading?.();
    await uploadAttachmentBytes(
      file,
      intent.upload,
      async () =>
        drive.scope === "workspace"
          ? (
              await api.PUT(`${workspaceIntentApi}/{intent_id}/content`, {
                params: {
                  path: {
                    org: drive.org,
                    workspace: drive.workspace,
                    intent_id: intent.intent_id,
                  },
                },
                headers: { "Content-Type": "application/octet-stream" },
                body: "",
                bodySerializer: () => file,
                ...transport,
              })
            ).response
          : (
              await api.PUT(`${orgIntentApi}/{intent_id}/content`, {
                params: {
                  path: { org: drive.org, intent_id: intent.intent_id },
                  query: { scope: drive.scope },
                },
                headers: { "Content-Type": "application/octet-stream" },
                body: "",
                bodySerializer: () => file,
                ...transport,
              })
            ).response,
      signal,
    );
    proof();
    signal?.throwIfAborted();
  } catch (error) {
    await cancelIntent(intent.intent_id);
    resetAttempt();
    throw error;
  }
  attempt.intentId = intent.intent_id;
  // A lost publish response is retried against the immutable intent, not by uploading again.
  return publish(attempt.intentId);
}

export async function deleteStagingFile(
  scope: Scope,
  path_id: string,
  expected_revision: number,
) {
  return required(
    await api.DELETE(`${spaceFilesApi}/{path_id}/staging`, {
      params: { path: { ...scope, path_id }, query: { expected_revision } },
    }),
  );
}

export async function deleteSpaceFile(
  target: SpaceDriveTarget | Scope,
  path_id: string,
  expected_revision: number,
) {
  const drive = asDrive(target);
  if (drive.scope === "workspace") {
    return required(
      await api.DELETE(`${spaceFilesApi}/{path_id}`, {
        params: {
          path: { org: drive.org, workspace: drive.workspace, path_id },
          query: { expected_revision },
        },
      }),
    );
  }
  return required(
    await api.DELETE(`${orgSpaceFilesApi}/{path_id}`, {
      params: {
        path: { org: drive.org, path_id },
        query: { scope: drive.scope, expected_revision },
      },
    }),
  );
}

export async function downloadVersion(
  target: SpaceDriveTarget | Scope,
  path_id: string,
  version_id: string,
) {
  const drive = asDrive(target);
  const ticket = required(
    drive.scope === "workspace"
      ? await api.POST(
          `${spaceFilesApi}/{path_id}/versions/{version_id}/download`,
          {
            params: {
              path: {
                org: drive.org,
                workspace: drive.workspace,
                path_id,
                version_id,
              },
            },
          },
        )
      : await api.POST(
          `${orgSpaceFilesApi}/{path_id}/versions/{version_id}/download`,
          {
            params: {
              path: { org: drive.org, path_id, version_id },
              query: { scope: drive.scope },
            },
          },
        ),
  );
  downloadTicket(ticket.url);
}

export async function promoteSpaceFile(
  source: SpaceDriveTarget | Scope,
  path_id: string,
  version_id: string,
  body: Schema<"PromoteSpaceFile">,
) {
  const drive = asDrive(source);
  return required(
    drive.scope === "workspace"
      ? await api.POST(
          `${spaceFilesApi}/{path_id}/versions/{version_id}/promote`,
          {
            params: {
              path: {
                org: drive.org,
                workspace: drive.workspace,
                path_id,
                version_id,
              },
            },
            body,
          },
        )
      : await api.POST(
          `${orgSpaceFilesApi}/{path_id}/versions/{version_id}/promote`,
          {
            params: {
              path: { org: drive.org, path_id, version_id },
              query: { scope: drive.scope },
            },
            body,
          },
        ),
  );
}

export const personalFileUsageOptions = (org: string) =>
  queryOptions({
    queryKey: orgKey(org, "personal-file-usage", "usage"),
    meta: { clearOnAccessLoss: true },
    queryFn: async ({ signal }) =>
      required(
        await api.GET(
          "/api/browser/organizations/{org}/space-files/personal-usage",
          { params: { path: { org } }, signal },
        ),
      ),
  });

export const organizationUsageKey = (org: string) =>
  orgKey(org, "organization-usage", "usage");

export async function fetchOrganizationUsage(
  org: string,
  query?: {
    workspace_after?: string;
    member_after?: string;
    detail_limit?: number;
  },
  signal?: AbortSignal,
) {
  return required(
    await api.GET("/api/browser/organizations/{org}/usage", {
      params: { path: { org }, ...(query ? { query } : {}) },
      ...(signal ? { signal } : {}),
    }),
  );
}

export const organizationUsageOptions = (org: string) =>
  queryOptions({
    queryKey: organizationUsageKey(org),
    meta: { clearOnAccessLoss: true },
    queryFn: ({ signal }) => fetchOrganizationUsage(org, undefined, signal),
  });

export async function setDefaultPersonalFileQuota(
  org: string,
  quota_bytes: number | null,
) {
  checkApiResult(
    await api.PUT(
      "/api/browser/organizations/{org}/file-quotas/default-personal",
      {
        params: { path: { org } },
        body: { quota_bytes },
      },
    ),
  );
}

export async function setMemberPersonalFileQuota(
  org: string,
  account: string,
  quota_bytes: number | null,
) {
  checkApiResult(
    await api.PUT(
      "/api/browser/organizations/{org}/members/{account}/personal-file-quota",
      {
        params: { path: { org, account } },
        body: { quota_bytes },
      },
    ),
  );
}
