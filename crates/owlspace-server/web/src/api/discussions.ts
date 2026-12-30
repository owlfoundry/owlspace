import { queryOptions } from "@tanstack/react-query";
import { checksum, uploadAttachmentBytes } from "./attachments";
import {
  ApiError,
  api,
  ensureOk,
  queryClient,
  required,
  sessionProof,
  type Schema,
} from "./session";
import {
  accessLost,
  workspaceApi,
  workspaceKey,
  type Scope,
} from "./workspace";
import { refreshWorkspace } from "./ws";

export const channelsApi = `${workspaceApi}/channels` as const;
export const channelApi = `${channelsApi}/{channel}` as const;
export const creationApi = `${workspaceApi}/channel-creation-policy` as const;
export type DiscussionPath = Scope & { channel: string };
const intentApi = `${channelApi}/messages/upload-intents` as const;
export const channelsOptions = (scope: Scope) =>
  queryOptions({
    queryKey: workspaceKey(scope, "channels", "list"),
    meta: { clearOnAccessLoss: true },
    queryFn: async ({ signal }) =>
      required(await api.GET(channelsApi, { params: { path: scope }, signal })),
  });
export const channelOptions = (path: DiscussionPath) =>
  queryOptions({
    queryKey: workspaceKey(path, "channels", "detail", {
      ownerId: path.channel,
    }),
    meta: { clearOnAccessLoss: true },
    queryFn: async ({ signal }) =>
      required(await api.GET(channelApi, { params: { path }, signal })),
  });
export const channelPolicyOptions = (scope: Scope) =>
  queryOptions({
    queryKey: workspaceKey(scope, "channel-policy", "policy"),
    queryFn: async ({ signal }) =>
      required(await api.GET(creationApi, { params: { path: scope }, signal })),
  });
export const refreshDiscussions = (scope: Scope) =>
  refreshWorkspace(scope, "channels");
export async function advanceChannelReadCursor(
  path: DiscussionPath,
  account: string,
  sequence: number,
) {
  const proof = sessionProof(account, path);
  const cursor = required(
    await api.PUT(`${channelApi}/read-cursor`, {
      params: { path },
      headers: proof(),
      body: { last_read_message_seq: sequence },
    }),
  );
  proof();
  // A list read started before the write may still report the old unread state.
  // Refetch just the sidebar projection; do not reload the discussion window.
  const list = { queryKey: channelsOptions(path).queryKey, exact: true };
  await queryClient.cancelQueries(list);
  proof();
  void queryClient.invalidateQueries(list);
  return cursor.last_read_message_seq;
}

export const isDm = (kind: Schema<"ChannelKind">) =>
  kind === "dm" || kind === "human_dm";

export const activeDm = (channel: Schema<"ChannelSummary">) =>
  isDm(channel.kind) && !channel.dm_hidden && !channel.dm_agent_removed;

export async function setDmVisibility(
  path: DiscussionPath,
  account: string,
  body: Schema<"SetDmVisibility">,
) {
  const proof = sessionProof(account, path);
  ensureOk(
    (
      await api.PUT(`${channelApi}/dm-visibility`, {
        params: { path },
        headers: proof(),
        body,
      })
    ).response,
  );
  proof();
  const { queryKey } = channelsOptions(path);
  await queryClient.cancelQueries({ queryKey, exact: true });
  proof();
  queryClient.setQueryData(queryKey, (rows) =>
    rows?.map((row) =>
      row.id !== path.channel
        ? row
        : {
            ...row,
            dm_hidden:
              body.hidden &&
              row.last_message_seq <=
                (body.through_seq ?? row.last_message_seq),
          },
    ),
  );
  void queryClient.invalidateQueries({ queryKey, exact: true });
}

export async function openDm(
  scope: Scope,
  kind: "human" | "agent",
  id: string,
  headers?: Record<string, string>,
) {
  return required(
    kind === "human"
      ? await api.PUT(`${workspaceApi}/human-dms/{account}`, {
          params: { path: { ...scope, account: id } },
          ...(headers && { headers }),
        })
      : await api.PUT(`${workspaceApi}/agent-dms/{agent}`, {
          params: { path: { ...scope, agent: id } },
          ...(headers && { headers }),
        }),
  );
}

type Submission = {
  key: string;
  file: File | null;
  body: Schema<"CreateMessage">;
  intent?: string;
  posted?: boolean;
};
export async function sendMessage(
  path: DiscussionPath,
  attempt: Submission,
  proof: () => void,
) {
  const { key, file, body } = attempt;
  const header = { "Idempotency-Key": key };
  try {
    if (file && !attempt.intent) {
      const sha256 = await checksum(file);
      proof();
      const intent = required(
        await api.POST(intentApi, {
          params: { path, header },
          body: {
            target: "append",
            expected_thread_epoch: body.expected_thread_epoch,
            operation_id: key,
            declared_size_bytes: file.size,
            content_type: file.type || "application/octet-stream",
            sha256,
          },
        }),
      );
      const intentPath = { ...path, intent: intent.intent_id };
      proof();
      try {
        await uploadAttachmentBytes(
          file,
          intent.upload,
          async () =>
            (
              await api.PUT(`${intentApi}/{intent}/content`, {
                params: { path: intentPath },
                headers: { "Content-Type": "application/octet-stream" },
                body: "",
                bodySerializer: () => file,
              })
            ).response,
        );
      } catch (error) {
        proof();
        await api
          .DELETE(`${intentApi}/{intent}`, { params: { path: intentPath } })
          .catch(() => {});
        throw error;
      }
      attempt.intent = intent.intent_id;
    }
    proof();
    attempt.posted = true;
    const result = required(
      await api.POST(`${channelApi}/messages`, {
        params: { path, header },
        body: {
          ...body,
          ...(file && attempt.intent
            ? {
                upload_intent_ids: [attempt.intent],
                filenames: { [attempt.intent]: file.name },
              }
            : {}),
        },
      }),
    );
    proof();
    return result;
  } catch (error) {
    if (
      attempt.intent &&
      error instanceof ApiError &&
      error.status < 500 &&
      !accessLost(error)
    ) {
      proof();
      await api
        .DELETE(`${intentApi}/{intent}`, {
          params: { path: { ...path, intent: attempt.intent } },
        })
        .catch(() => {});
      delete attempt.intent;
    }
    throw error;
  }
}
