import { checksum, downloadTicket, uploadAttachmentBytes } from "./attachments";
import { ApiError, api, required, sessionProof } from "./session";
import { workspaceApi, type Scope } from "./workspace";

export const spaceFilesApi = `${workspaceApi}/space-files` as const;
const intentApi = `${spaceFilesApi}/upload-intents` as const;

export async function spaceFileAtPath(scope: Scope, path: string) {
  const result = await api.GET(`${spaceFilesApi}/by-path`, {
    params: { path: scope, query: { path } },
  });
  return result.response.status === 404 ? null : required(result);
}

export async function fileRevision(scope: Scope, path: string) {
  return (await spaceFileAtPath(scope, path))?.revision ?? 0;
}

export async function publishFile(
  scope: Scope,
  account: string,
  path: string,
  expected_revision: number,
  file: File,
  operation_id: string,
) {
  const proof = sessionProof(account, scope);
  const sha256 = await checksum(file);
  proof();
  const intent = required(
    await api.POST(intentApi, {
      params: { path: scope },
      body: {
        path,
        expected_revision,
        operation_id,
        sha256,
        content_type: file.type || "application/octet-stream",
        declared_size_bytes: file.size,
      },
    }),
  );
  const pathParams = { ...scope, intent_id: intent.intent_id };
  proof();
  try {
    await uploadAttachmentBytes(
      file,
      intent.upload,
      async () =>
        (
          await api.PUT(`${intentApi}/{intent_id}/content`, {
            params: { path: pathParams },
            headers: { "Content-Type": "application/octet-stream" },
            body: "",
            bodySerializer: () => file,
          })
        ).response,
    );
  } catch (error) {
    proof();
    await api
      .DELETE(`${intentApi}/{intent_id}`, { params: { path: pathParams } })
      .catch(() => {});
    throw error;
  }
  proof();
  try {
    return required(
      await api.POST(`${intentApi}/{intent_id}/publish`, {
        params: { path: pathParams },
      }),
    );
  } catch (error) {
    if (error instanceof ApiError && error.status < 500) {
      proof();
      await api
        .DELETE(`${intentApi}/{intent_id}`, { params: { path: pathParams } })
        .catch(() => {});
    }
    throw error;
  }
}

export async function downloadVersion(
  scope: Scope,
  path_id: string,
  version_id: string,
) {
  const ticket = required(
    await api.POST(
      `${spaceFilesApi}/{path_id}/versions/{version_id}/download`,
      { params: { path: { ...scope, path_id, version_id } } },
    ),
  );
  downloadTicket(ticket.url);
}
