import type { Schema } from "./session";

export const commentAttachmentCap = (
  usage?: Pick<Schema<"ChatFileUsage">, "attachment_cap">,
) => usage?.attachment_cap ?? 32;

export function appendCommentFiles<T>(
  current: readonly T[],
  incoming: readonly T[],
  cap: number,
) {
  if (current.length + incoming.length <= cap) return [...current, ...incoming];
}

const concurrentUploads = 4;

export async function uploadCommentBatch<
  F extends { name: string },
  I extends { intent_id: string },
>(
  files: readonly F[],
  create: (_file: F, _index: number) => Promise<I>,
  upload: (_file: F, _intent: I) => Promise<void>,
  commit: (
    _attachments: Pick<
      Schema<"WriteComment">,
      "upload_intent_ids" | "filenames"
    >,
  ) => Promise<void>,
  cancel: (_intent: I) => Promise<unknown>,
  signal: AbortSignal,
) {
  const acquired: I[] = [];
  const uploaded: { id: string; name: string }[] = [];
  try {
    for (let start = 0; start < files.length; start += concurrentUploads) {
      signal.throwIfAborted();
      // Wait for the whole cohort before cleanup so no successful intent is lost.
      const results = await Promise.allSettled(
        files
          .slice(start, start + concurrentUploads)
          .map(async (file, offset) => {
            signal.throwIfAborted();
            const intent = await create(file, start + offset);
            acquired.push(intent);
            signal.throwIfAborted();
            await upload(file, intent);
            return { id: intent.intent_id, name: file.name };
          }),
      );
      for (const result of results) {
        if (result.status === "rejected") throw result.reason;
        uploaded.push(result.value);
      }
    }
    signal.throwIfAborted();
    await commit({
      upload_intent_ids: uploaded.map(({ id }) => id),
      filenames: Object.fromEntries(uploaded.map(({ id, name }) => [id, name])),
    });
  } catch (error) {
    for (let start = 0; start < acquired.length; start += concurrentUploads) {
      await Promise.allSettled(
        acquired
          .slice(start, start + concurrentUploads)
          .map(async (intent) => cancel(intent)),
      );
    }
    throw error;
  }
}

// Both entry points share one operation slot; each operation runs at most one cohort.
export function createCommentUploadOwner() {
  let active: AbortController | undefined;
  const listeners = new Set<() => void>();
  const notify = () => listeners.forEach((listener) => listener());
  return {
    busy: () => !!active,
    subscribe(listener: () => void) {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
    async run(operation: (_signal: AbortSignal) => Promise<void>) {
      if (active) return;
      const controller = new AbortController();
      active = controller;
      notify();
      try {
        await operation(controller.signal);
      } catch (error) {
        if (!controller.signal.aborted) throw error;
      } finally {
        active = undefined;
        notify();
      }
    },
    cancel() {
      active?.abort();
    },
  };
}
