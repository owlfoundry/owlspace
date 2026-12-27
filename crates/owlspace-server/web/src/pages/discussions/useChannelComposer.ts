import { useState } from "react";
import { useAction } from "../../components/ui/action";
import { ApiError, type Schema } from "../../api/session";
import {
  refreshDiscussions,
  sendMessage,
  type DiscussionPath,
} from "../../api/discussions";

export type Mention = {
  id: string;
  label: string;
  kind: "agent" | "human";
  presence?: Schema<"AgentPresence">;
  avatarUrl?: string | null | undefined;
  harness?: string | null | undefined;
};

// The selected conversation owns the draft even while its posting controls are absent.
export function useChannelComposer(
  path: DiscussionPath,
  account: string,
  canSend: boolean,
  epoch: number,
  messages: ReadonlyMap<string, Schema<"MessageSummary">>,
  onError: (_error: unknown) => void,
) {
  const action = useAction();
  const [draft, setDraft] = useState("");
  const [mentions, setMentions] = useState<Mention[]>([]);
  const [replyId, setReplyId] = useState<string>();
  const [file, setFile] = useState<File | null>(null);
  const [retry, setRetry] = useState<Parameters<typeof sendMessage>[2]>();
  const reply = replyId ? messages.get(replyId) : undefined;
  const invalidReply =
    !!replyId && (!reply || !!reply.deleted_at || reply.thread_epoch !== epoch);
  const blocked = !retry && ((!draft.trim() && !file) || invalidReply);
  function send(onSent: () => Promise<unknown>) {
    if (!canSend || blocked) return;
    const entry = retry ?? {
      key: crypto.randomUUID(),
      file,
      body: {
        expected_thread_epoch: epoch,
        reply_to_message_id: replyId ?? null,
        body: draft,
        mentioned_account_ids: mentions
          .filter(({ kind }) => kind === "human")
          .map(({ id }) => id),
        mentioned_agent_ids: mentions
          .filter(({ kind }) => kind === "agent")
          .map(({ id }) => id),
      },
    };
    return action.run(async () => {
      try {
        await sendMessage(path, account, entry);
      } catch (error) {
        setRetry(
          error instanceof ApiError && error.status < 500 ? undefined : entry,
        );
        onError(error);
        if (error instanceof ApiError && error.status === 409)
          await refreshDiscussions(path);
        throw error;
      }
      setRetry(undefined);
      setReplyId(undefined);
      setDraft("");
      setMentions([]);
      setFile(null);
      await onSent();
      await refreshDiscussions(path);
    });
  }
  return {
    action,
    draft,
    setDraft,
    mentions,
    setMentions,
    replyId,
    setReplyId,
    reply,
    file,
    setFile,
    invalidReply,
    blocked,
    send,
    uncertain: !!retry,
    locked: action.pending || !!retry,
  };
}
