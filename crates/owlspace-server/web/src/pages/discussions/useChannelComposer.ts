import { useEffect, useLayoutEffect, useState } from "react";
import { useQuery } from "@tanstack/react-query";
import {
  canReplay,
  channelOutbox,
  drainChannelOutbox,
  releaseEmptyOutbox,
  type OutboxEntry,
} from "../../api/channel-outbox";
import { mentionFields } from "../../api/discussion-identity";
import { channelAcknowledgments } from "../../api/discussion-queries";
import { queryClient, sessionProof, type Schema } from "../../api/session";
import type { DiscussionPath } from "../../api/discussions";
import type { MentionAnchor } from "../../components/ui/mention-text";

export function useChannelComposer(
  path: DiscussionPath,
  account: string,
  canSend: boolean,
  epoch: number,
  messages: ReadonlyMap<string, Schema<"MessageSummary">>,
  generation: number,
  tail: readonly Schema<"MessageSummary">[] | undefined,
) {
  const [draft, setDraft] = useState("");
  const [mentions, setMentions] = useState<MentionAnchor[]>([]);
  const [replyId, setReplyId] = useState<string>();
  const [file, setFile] = useState<File | null>(null);
  const [draftGeneration, setDraftGeneration] = useState(generation);
  if (draftGeneration !== generation) {
    setDraftGeneration(generation);
    setDraft("");
    setMentions([]);
    setReplyId(undefined);
    setFile(null);
  }

  const { org, workspace, channel } = path;
  const options = channelOutbox(path, generation);
  const { data: outbox } = useQuery(options);
  // Only a mounted, authorized composer can change whether it may send. The
  // authorized queue keeps draining if the user switches conversations.
  useLayoutEffect(() => {
    const scope = { org, workspace, channel };
    const { queryKey } = channelOutbox(scope, generation);
    queryClient.setQueryData(
      queryKey,
      (value) => value && { ...value, canSend, epoch },
    );
    if (canSend) void drainChannelOutbox(scope, generation);
  }, [org, workspace, channel, generation, canSend, epoch]);
  useEffect(
    () => () => {
      // Let the query observer unsubscribe before collecting an empty queue.
      queueMicrotask(() =>
        releaseEmptyOutbox({ org, workspace, channel }, generation),
      );
    },
    [org, workspace, channel, generation],
  );

  const acknowledgments = channelAcknowledgments(path, generation);
  const { data: acknowledged } = useQuery(acknowledgments);
  useEffect(() => {
    if (!acknowledged) return;
    const oldest = tail?.[0]?.seq;
    const remaining = acknowledged.filter((message) => {
      const observed =
        messages.get(message.id) ?? tail?.find(({ id }) => id === message.id);
      return (
        (oldest === undefined || message.seq >= oldest) &&
        (!observed || observed.revision < message.revision)
      );
    });
    if (remaining.length !== acknowledged.length)
      queryClient.setQueryData(acknowledgments.queryKey, remaining);
  }, [acknowledged, acknowledgments.queryKey, messages, tail]);

  const reply = replyId
    ? (messages.get(replyId) ?? acknowledged?.find(({ id }) => id === replyId))
    : undefined;
  const invalidReply =
    !!replyId && (!reply || !!reply.deleted_at || reply.thread_epoch !== epoch);
  const blocked = (!draft.trim() && !file) || invalidReply;
  const process = () => void drainChannelOutbox(path, generation);

  function send() {
    if (!canSend || blocked) return;
    const proof = sessionProof(account, path);
    try {
      proof();
    } catch {
      return;
    }
    const entry: OutboxEntry = {
      key: crypto.randomUUID(),
      file,
      mentions,
      proof,
      body: {
        expected_thread_epoch: epoch,
        reply_to_message_id: replyId ?? null,
        body: draft,
        ...mentionFields(mentions),
      },
    };
    queryClient.setQueryData(options.queryKey, (value) => ({
      canSend,
      epoch,
      entries: [...(value?.entries ?? []), entry],
    }));
    setDraft("");
    setMentions([]);
    setReplyId(undefined);
    setFile(null);
    process();
  }

  function retry(entry: OutboxEntry) {
    if (!canSend || !canReplay(entry)) return;
    queryClient.setQueryData(
      options.queryKey,
      (value) =>
        value && {
          ...value,
          entries: value.entries.map((item) =>
            item.key === entry.key && item.failure
              ? { ...item, failure: undefined }
              : item,
          ),
        },
    );
    process();
  }

  function dismiss(entry: OutboxEntry) {
    if (!entry.failure) return;
    queryClient.setQueryData(
      options.queryKey,
      (value) =>
        value && {
          ...value,
          entries: value.entries.filter(
            (item) => item.key !== entry.key || !item.failure,
          ),
        },
    );
    process();
  }

  const emptyDraft = !draft && !file && !replyId;
  function restore(entry: OutboxEntry) {
    if (!emptyDraft || !entry.failure || entry.failure.uncertain) return;
    setDraft(entry.body.body ?? "");
    setMentions(entry.mentions);
    setFile(entry.file);
    setReplyId(entry.body.reply_to_message_id ?? undefined);
    dismiss(entry);
  }

  return {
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
    entries: outbox?.entries ?? [],
    retry,
    dismiss,
    restore,
    emptyDraft,
    acknowledged,
  };
}
