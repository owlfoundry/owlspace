import { checksum, uploadAttachmentBytes } from "./attachments";
import { checkRevision } from "./boards";
import { uploadCommentBatch } from "./comment-attachments";
import {
  cardCommentApi as commentApi,
  cardCommentsApi as commentsApi,
} from "./discussion-queries";
import {
  api,
  apiErrorCode,
  checkApiResult,
  required,
  sessionProof,
  type Schema,
} from "./session";
import type { Scope } from "./workspace";

const intentApi = `${commentsApi}/upload-intents` as const;

export function checkCommentWrite(
  result: { response: Response; error?: unknown },
  attached: boolean,
) {
  const code = apiErrorCode(result.error);
  // Text-only comments use the Kanban stale-card error. Upload reservations
  // and publications use the file revision code, alongside unrelated 409s.
  if (code === "revision_conflict" || (!attached && code === "stale_revision"))
    checkRevision(result);
  else checkApiResult(result);
}

export async function writeComment(
  path: Scope & { card: string },
  body: Schema<"WriteComment">,
  key: string,
  comment?: string,
  proof?: ReturnType<typeof sessionProof>,
) {
  const header = { "Idempotency-Key": key };
  const result = comment
    ? await api.PATCH(commentApi, {
        params: { path: { ...path, comment }, header },
        body,
      })
    : await api.POST(commentsApi, {
        params: { path, header },
        ...(proof && { headers: proof() }),
        body,
      });
  checkCommentWrite(result, !!body.upload_intent_ids?.length);
}

export async function uploadCardComment(
  path: Scope & { card: string },
  account: string,
  revision: number,
  files: readonly File[],
  signal: AbortSignal,
  comment?: Pick<
    Schema<"WriteComment">,
    "body" | "mentioned_agent_ids" | "mentioned_account_ids"
  >,
) {
  const key = crypto.randomUUID();
  const proof = sessionProof(account, path);
  await uploadCommentBatch(
    files,
    async (file, index) => {
      const sha256 = await checksum(file);
      signal.throwIfAborted();
      // Let an issued reservation return its ID so cancellation can clean it up.
      const result = await api.POST(intentApi, {
        params: { path, header: { "Idempotency-Key": key } },
        headers: proof(),
        body: {
          expected_revision: revision,
          content_type: file.type || "application/octet-stream",
          declared_size_bytes: file.size,
          sha256,
          // Every intent belongs to the same comment operation, with its own upload identity.
          operation_id: `${key}-${index}`,
        },
      });
      checkCommentWrite(result, true);
      return required(result);
    },
    async (file, intent) => {
      signal.throwIfAborted();
      proof();
      await uploadAttachmentBytes(
        file,
        intent.upload,
        async () =>
          (
            await api.PUT(`${intentApi}/{intent}/content`, {
              params: { path: { ...path, intent: intent.intent_id } },
              headers: {
                ...proof(),
                "Content-Type": "application/octet-stream",
              },
              body: "",
              bodySerializer: () => file,
              signal,
            })
          ).response,
        signal,
      );
    },
    (attachments) =>
      writeComment(
        path,
        {
          expected_revision: revision,
          body: "",
          ...comment,
          ...attachments,
        },
        key,
        undefined,
        proof,
      ),
    (intent) =>
      api.DELETE(`${intentApi}/{intent}`, {
        params: { path: { ...path, intent: intent.intent_id } },
        headers: proof(),
      }),
    signal,
  );
}
