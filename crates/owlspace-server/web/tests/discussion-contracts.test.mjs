import assert from "node:assert/strict";
import { test } from "node:test";
import { setTimeout as nextTask } from "node:timers/promises";
import { fileURLToPath, URL } from "node:url";
import {
  QueryObserver,
  QueryClient,
  QueryClientProvider,
} from "@tanstack/react-query";
import { act, createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import {
  acknowledgedHistory,
  historyEntries,
} from "../src/api/channel-history.ts";
import {
  mentionQuery,
  rebaseMentions,
} from "../src/components/ui/mention-text.ts";
import { refreshWorkspaceQueries } from "../src/api/realtime-policy.ts";
import { MemoryRouter } from "react-router";
import { createServer } from "vite";
import { lifecycleHarness } from "./lifecycle-harness.mjs";
import {
  attachmentConfirmationCurrent,
  attachmentRemoval,
} from "../src/api/attachment-model.ts";
import {
  appendCommentFiles,
  commentAttachmentCap,
  uploadCommentBatch,
} from "../src/api/comment-attachments.ts";
import {
  completeDiscussion,
  discussionDetailKey,
} from "../src/api/discussion-projection.ts";
import {
  boardViewNameLimit,
  cardTitleLimit,
  commentBodyLimit,
  labelDescriptionLimit,
  scalarCount,
  utf8Size,
} from "../src/api/text-limits.ts";

const scope = { org: "design", workspace: "studio" };
const summary = {
  id: "message",
  revision: 3,
  body: "preview",
  body_bytes: 12345,
  body_truncated: true,
};
const full = { id: summary.id, revision: summary.revision, body: "full body" };

test("body or metadata truncation requires a full entry at exactly the displayed revision", () => {
  for (const projection of [
    summary,
    { ...summary, body_truncated: false, metadata_truncated: true },
  ]) {
    assert.equal(completeDiscussion(projection, undefined), undefined);
    assert.equal(
      completeDiscussion(projection, { ...full, id: "other" }),
      undefined,
    );
    assert.equal(
      completeDiscussion(projection, { ...full, revision: 4 }),
      undefined,
    );
    assert.equal(completeDiscussion(projection, full), full);
  }
  const untruncated = { ...summary, body_truncated: false };
  assert.equal(completeDiscussion(untruncated, undefined), untruncated);
  const key = discussionDetailKey(scope, "channels", "thread", summary, 0);
  assert.notDeepEqual(
    key,
    discussionDetailKey(scope, "cards", "thread", summary, 0),
  );
  assert.notDeepEqual(
    key,
    discussionDetailKey(
      scope,
      "channels",
      "thread",
      { ...summary, revision: 4 },
      0,
    ),
  );
  assert.notDeepEqual(
    key,
    discussionDetailKey(
      { ...scope, workspace: "other" },
      "channels",
      "thread",
      summary,
      0,
    ),
  );
  assert.notDeepEqual(
    key,
    discussionDetailKey(scope, "channels", "thread", summary, 1),
  );
});

test("a projected message offers full content but cannot rewrite or copy the projected text", async (t) => {
  for (const [name, value] of Object.entries({
    document: { baseURI: "https://owlspace.test/" },
    window: { addEventListener() {} },
    location: { origin: "https://owlspace.test" },
    BroadcastChannel: undefined,
  })) {
    const original = Object.getOwnPropertyDescriptor(globalThis, name);
    Object.defineProperty(globalThis, name, { configurable: true, value });
    t.after(() =>
      original
        ? Object.defineProperty(globalThis, name, original)
        : delete globalThis[name],
    );
  }
  const vite = await createServer({
    root: fileURLToPath(new URL("../", import.meta.url)),
    configFile: false,
    server: { middlewareMode: true, ws: false },
  });
  t.after(() => vite.close());
  const { MessageRow } = await vite.ssrLoadModule(
    "/src/pages/discussions/Message.tsx",
  );
  const { api, queryClient } = await vite.ssrLoadModule("/src/api/session.ts");
  queryClient.setQueryData(
    discussionDetailKey(scope, "channels", "thread", summary, 0),
    full,
  );
  const render = (body, permissions = {}) =>
    renderToStaticMarkup(
      createElement(
        QueryClientProvider,
        { client: queryClient },
        createElement(
          MemoryRouter,
          {},
          createElement(MessageRow, {
            path: { ...scope, channel: "thread" },
            entry: {
              ...summary,
              ...body,
              author_account_id: "alex",
              created_at: "2026-01-01T12:00:00Z",
              link_locations: [],
              linked_cards: [],
            },
            cardLink: (id) => `/cards/${id}`,
            people: { roster: [], agents: [] },
            account: "alex",
            workspace: "Studio",
            canWrite: true,
            canSend: true,
            attachmentsEnabled: true,
            ...permissions,
          }),
        ),
      ),
    );
  const outsideMenus = (markup) =>
    markup.replace(/<div class="action-menu-items"[^>]*>[\s\S]*?<\/div>/g, "");
  const desktopActions = (markup) =>
    /<div class="message-actions-desktop"[^>]*>([\s\S]*?)<\/div>/.exec(
      markup,
    )?.[1] ?? "";
  const projected = render({});
  assert.match(projected, /Load full content/);
  assert.doesNotMatch(projected, /data-message-body-complete/);
  assert.match(projected, /<button[^>]*disabled[^>]*>Copy full text<\/button>/);
  const labels = [
    "Copy full text",
    "Link Card",
    "Create Card from Message",
    "Edit message",
    "Delete message",
  ];
  for (const label of labels) {
    assert.match(
      desktopActions(projected),
      new RegExp(`<button[^>]*aria-label="${label}"[^>]*disabled`, "i"),
    );
  }
  assert.doesNotMatch(projected, /full body/);
  const complete = { body_truncated: false };
  const untruncated = render(complete);
  assert.match(
    untruncated,
    /<button(?:(?!disabled)[^>])*>Copy full text<\/button>/,
  );
  assert.equal((untruncated.match(/class="action-menu"/g) ?? []).length, 1);
  assert.doesNotMatch(desktopActions(untruncated), /popover|disabled/);
  assert.doesNotMatch(untruncated, /Load full content/);
  assert.match(untruncated, /data-message-body-complete="true"/);
  const otherAuthor = desktopActions(render(complete, { account: "other" }));
  assert.match(otherAuthor, /Create Card from Message/i);
  assert.doesNotMatch(otherAuthor, /Link Card|Edit message|Delete message/i);
  const readOnly = desktopActions(
    render(complete, { canWrite: false, canSend: false }),
  );
  assert.match(readOnly, /Copy full text/);
  assert.doesNotMatch(
    readOnly,
    /Link Card|Create Card|Edit message|Delete message/i,
  );

  await t.test(
    "discussion messages render Markdown blocks and keep the soft line break",
    () => {
      const body = [
        "First line with **bold**, *italic*, and `inline`.",
        "Second line with a [link](https://example.test/guide).",
        "",
        "- Item one",
        "- Item two",
        "",
        "1. Step one",
        "2. Step two",
        "",
        "> Quoted text",
        "",
        "```text",
        "  indented line",
        "```",
      ].join("\n");
      const markup = render({ ...complete, body });
      assert.match(
        markup,
        /<strong>bold<\/strong>, <em>italic<\/em>, and <code>inline<\/code>\.\nSecond line/,
      );
      assert.match(
        markup,
        /<a href="https:\/\/example\.test\/guide"[^>]*>link<\/a>/,
      );
      assert.match(
        markup,
        /<ul>\s*<li>Item one<\/li>\s*<li>Item two<\/li>\s*<\/ul>/,
      );
      assert.match(
        markup,
        /<ol>\s*<li>Step one<\/li>\s*<li>Step two<\/li>\s*<\/ol>/,
      );
      assert.match(
        markup,
        /<blockquote>\s*<p>Quoted text<\/p>\s*<\/blockquote>/,
      );
      assert.match(
        markup,
        /<pre><code class="language-text"> {2}indented line\n<\/code><\/pre>/,
      );
    },
  );

  await t.test(
    "card comments do not allow editing or copying metadata-only projections",
    async () => {
      const { CardDiscussion } = await vite.ssrLoadModule(
        "/src/pages/boards/CardNotes.tsx",
      );
      const renderComment = (metadata_truncated) =>
        renderToStaticMarkup(
          createElement(
            QueryClientProvider,
            { client: queryClient },
            createElement(
              MemoryRouter,
              {},
              createElement(CardDiscussion, {
                scope,
                card: {
                  id: "card",
                  linked_discussions: [],
                  linked_comments: [],
                },
                account: "alex",
                cardLink: (id) => `/cards/${id}`,
                people: { roster: [], agents: [] },
                writable: true,
                comments: {
                  data: {
                    pages: [
                      {
                        items: [
                          {
                            ...summary,
                            linked_cards: [],
                            mentioned_account_ids: [],
                            mentioned_agent_ids: [],
                            body_truncated: false,
                            metadata_truncated,
                            author_account_id: "alex",
                            created_at: "2026-01-01T12:00:00Z",
                          },
                        ],
                      },
                    ],
                  },
                },
              }),
            ),
          ),
        );
      const projected = renderComment(true);
      assert.match(
        projected,
        /<button[^>]*disabled[^>]*>Edit comment<\/button>/,
      );
      assert.match(
        projected,
        /<button[^>]*disabled[^>]*>Copy full text<\/button>/,
      );
      assert.match(projected, /Load full content/);
      const untruncated = renderComment(false);
      assert.match(
        untruncated,
        /<button(?:(?!disabled)[^>])*>Edit comment<\/button>/,
      );
      assert.doesNotMatch(
        outsideMenus(untruncated),
        /Edit comment|Copy full text|Delete comment/,
      );
      assert.doesNotMatch(untruncated, /<details[^>]*comment-delete/);
    },
  );

  await t.test(
    "committed edit survives a 503 history refresh and is the revision used to delete",
    async (t) => {
      const { applyChannelMessageEdit, channelHistoryOptions } =
        await vite.ssrLoadModule("/src/api/discussion-queries.ts");
      const client = new QueryClient({
        defaultOptions: { queries: { retry: false } },
      });
      t.after(() => client.clear());
      const path = { ...scope, channel: "thread" };
      const message = {
        ...summary,
        channel_id: path.channel,
        body_truncated: false,
        mentioned_agent_ids: [],
      };
      const updated = {
        id: message.id,
        channel_id: path.channel,
        revision: 4,
        message: { ...message, revision: 4, body: "Revised body." },
      };
      const page = {
        ...path,
        messages: [message, { ...message, id: "other" }],
        has_earlier: false,
        has_more: false,
      };
      t.mock.method(api, "GET", async () => ({
        response: new globalThis.Response(null, { status: 503 }),
      }));
      const options = channelHistoryOptions(path, 0);
      const history = page;
      client.setQueryData(options.queryKey, history);
      const other = channelHistoryOptions(
        { ...path, workspace: "other" },
        0,
      ).queryKey;
      const nextGeneration = channelHistoryOptions(path, 1).queryKey;
      client.setQueryData(other, history);
      client.setQueryData(nextGeneration, history);
      const observer = new QueryObserver(client, {
        ...options,
        refetchOnMount: false,
      });
      const remove = observer.subscribe(() => {});
      t.after(remove);
      await applyChannelMessageEdit(
        client,
        { ...path, message: message.id },
        0,
        updated,
        () => {},
      );
      await client.invalidateQueries({
        queryKey: options.queryKey,
        exact: true,
      });
      assert.equal(observer.getCurrentResult().error?.status, 503);
      const [row, untouched] = observer.getCurrentResult().data.messages;
      assert.equal(row.revision, updated.revision);
      assert.equal(row.body, "Revised body.");
      assert.equal(row.body_bytes, 13);
      assert.equal(untouched.revision, message.revision);
      assert.equal(
        client.getQueryData(other).messages[0].revision,
        message.revision,
      );
      assert.equal(
        client.getQueryData(nextGeneration).messages[0].revision,
        message.revision,
      );
      await applyChannelMessageEdit(
        client,
        { ...path, message: message.id },
        0,
        { ...updated, message },
        () => {},
      );
      assert.equal(
        client.getQueryData(options.queryKey).messages[0].revision,
        updated.revision,
      );
    },
  );

  await t.test(
    "a stale edit proof does not abort another identity's in-flight GET at the same history key",
    async (t) => {
      const { applyChannelMessageEdit, channelHistoryOptions } =
        await vite.ssrLoadModule("/src/api/discussion-queries.ts");
      const client = new QueryClient();
      t.after(() => client.clear());
      const path = { ...scope, channel: "thread", message: summary.id };
      const started = Promise.withResolvers();
      const finish = Promise.withResolvers();
      t.mock.method(api, "GET", async (_route, { signal }) => {
        started.resolve(signal);
        return finish.promise;
      });
      const options = channelHistoryOptions(path, 0);
      const pending = client.fetchQuery(options);
      const signal = await started.promise;
      const invalid = new Error("Identity changed");
      try {
        await assert.rejects(
          applyChannelMessageEdit(
            client,
            path,
            0,
            {
              id: summary.id,
              channel_id: path.channel,
              revision: 4,
              message: { ...summary, channel_id: path.channel, revision: 4 },
            },
            () => {
              throw invalid;
            },
          ),
          (error) => error === invalid,
        );
        assert.equal(signal.aborted, false);
        assert.equal(
          client.getQueryState(options.queryKey).fetchStatus,
          "fetching",
        );
      } finally {
        finish.resolve({
          response: new globalThis.Response(),
          data: { messages: [] },
        });
        await pending;
      }
    },
  );

  await t.test(
    "comment delete conflict dismisses the reviewed revision before refreshing and never retries",
    async (t) => {
      const { deleteCardComment } = await vite.ssrLoadModule(
        "/src/pages/boards/CardNotes.tsx",
      );
      const path = { ...scope, card: "card", comment: "comment" };
      const operations = [];
      let status = 409;
      t.mock.method(api, "DELETE", async (route, { params }) => {
        assert.equal(
          route,
          "/api/browser/organizations/{org}/workspaces/{workspace}/cards/{card}/comments/{comment}",
        );
        assert.deepEqual(params.path, path);
        operations.push(params.query.expected_revision);
        return {
          response: new globalThis.Response(null, { status }),
          error: { current_revision: 4 },
        };
      });
      const dismiss = () => operations.push("dismiss");
      const refresh = async () => operations.push("refresh");
      await deleteCardComment(path, 3, dismiss, refresh);
      assert.deepEqual(operations, [3, "dismiss", "refresh"]);
      operations.length = 0;
      status = 503;
      await assert.rejects(deleteCardComment(path, 4, dismiss, refresh), {
        status: 503,
      });
      assert.deepEqual(operations, [4]);
      operations.length = 0;
      status = 204;
      await deleteCardComment(path, 4, dismiss, refresh);
      assert.deepEqual(operations, [4, "refresh"]);
    },
  );

  await t.test(
    "a channels hint reads just the server tail and visible blocks after browsing 20 pages",
    async (t) => {
      const {
        channelBrowseOptions,
        channelHistoryOptions,
        channelHistoryBlockOptions,
      } = await vite.ssrLoadModule("/src/api/discussion-queries.ts");
      const client = new QueryClient({
        defaultOptions: { queries: { staleTime: Infinity, retry: false } },
      });
      const path = { ...scope, channel: "thread" };
      const requests = [];
      const messages = Array.from({ length: 1051 }, (_, i) => ({
        id: `message-${i + 1}`,
        seq: i + 1,
        revision: 1,
        attachment_count: 0,
      }));
      let end = 1050;
      t.mock.method(api, "GET", async (route, { params }) => {
        assert.match(route, /\/channels\/\{channel\}\/messages$/);
        assert.deepEqual(params.path, path);
        requests.push(params.query);
        const { before_seq: before, after_seq: after, limit } = params.query;
        const right = before === undefined ? end : before - 1;
        const first = after ?? Math.max(0, right - limit);
        const last = Math.min(right, first + limit);
        return {
          response: new globalThis.Response(),
          data: {
            messages: messages.slice(first, last),
            has_earlier: first > 0,
            has_more: after !== undefined && last < end,
            next_after_seq: after !== undefined && last < end ? last : null,
          },
        };
      });
      const tail = channelHistoryOptions(path, 0);
      assert.equal((await client.fetchQuery(tail)).messages[0].seq, 1001);
      const browse = Array.from({ length: 20 }, (_, i) =>
        channelBrowseOptions(path, 0, { before_seq: 1001 - i * 50 }),
      );
      for (const option of browse) await client.fetchQuery(option);
      const visible = [0, 50].map((start) =>
        channelHistoryBlockOptions(path, 0, start, true),
      );
      const offscreen = channelHistoryBlockOptions(path, 0, 700, false);
      await Promise.all(
        [...visible, offscreen].map((option) => client.fetchQuery(option)),
      );
      const observers = [
        tail,
        ...visible,
        offscreen,
        ...browse.map((option) => ({ ...option, enabled: false })),
      ].map((option) => new QueryObserver(client, option));
      const stops = observers.map((observer) => observer.subscribe(() => {}));
      t.after(() => {
        stops.forEach((stop) => stop());
        client.clear();
      });
      requests.length = 0;
      end++;
      messages[0] = {
        ...messages[0],
        revision: 2,
        deleted_at: "2026-01-01T00:00:00Z",
      };
      messages[50] = { ...messages[50], attachment_count: 1 };
      messages[700] = {
        ...messages[700],
        revision: 2,
        body: "edited offscreen",
      };
      await refreshWorkspaceQueries(client, scope, "channels");
      assert.deepEqual(
        requests.map(({ after_seq }) => after_seq).sort((a, b) => a - b),
        [0, 50, 1050],
      );
      assert.ok(
        requests.every(
          ({ before_seq, limit }) => before_seq === undefined && limit === 50,
        ),
      );
      const merged = historyEntries(
        [...browse, tail, ...visible, offscreen].map(({ queryKey }) =>
          client.getQueryData(queryKey),
        ),
      );
      assert.equal(merged.length, 1051);
      assert.equal(merged[0].deleted_at, messages[0].deleted_at);
      assert.equal(
        merged[50].attachment_count,
        1,
        "enrichment updates even at equal revision",
      );
      assert.equal(
        merged[700].revision,
        1,
        "offscreen history is not replayed",
      );
      assert.equal(
        client.getQueryState(offscreen.queryKey).isInvalidated,
        true,
      );
      observers[3].setOptions({ ...offscreen, enabled: true });
      await observers[3].refetch({ cancelRefetch: false });
      assert.equal(
        client.getQueryData(offscreen.queryKey).messages[0].body,
        "edited offscreen",
      );
      assert.equal(requests.at(-1).after_seq, 700);
    },
  );

  await t.test(
    "a missing deep link preserves the draft until channel access is denied",
    async (t) => {
      const { channelBrowseOptions, channelHistoryOptions } =
        await vite.ssrLoadModule("/src/api/discussion-queries.ts");
      const { channelOutbox } = await vite.ssrLoadModule(
        "/src/api/channel-outbox.ts",
      );
      const path = { ...scope, channel: "around-access" };
      const outbox = channelOutbox(path, 0).queryKey;
      const latest = channelHistoryOptions(path, 0).queryKey;
      const seek = channelBrowseOptions(path, 0, {
        around_message_id: "missing",
      });
      queryClient.setQueryData(outbox, { entries: [{ draft: "keep this" }] });
      queryClient.setQueryData(latest, { messages: [summary] });
      const requests = [];
      let allowed = true;
      t.mock.method(api, "GET", async (route, { params }) => {
        const isHistory = route.endsWith("/messages");
        requests.push(
          isHistory ? params.query.around_message_id : "authorize channel",
        );
        return isHistory || !allowed
          ? { response: new globalThis.Response(null, { status: 404 }) }
          : { response: new globalThis.Response(), data: { id: path.channel } };
      });
      await assert.rejects(queryClient.fetchQuery(seek), { status: 404 });
      assert.deepEqual(requests, ["missing", "authorize channel"]);
      assert.ok(queryClient.getQueryData(outbox));
      assert.ok(queryClient.getQueryData(latest));
      allowed = false;
      await assert.rejects(queryClient.fetchQuery(seek));
      assert.equal(queryClient.getQueryData(outbox), undefined);
      assert.equal(queryClient.getQueryData(latest), undefined);
    },
  );

  await t.test(
    "a hint replaces an in-flight revision read without cancelling a prepend",
    async (t) => {
      const { channelBrowseOptions, channelHistoryBlockOptions } =
        await vite.ssrLoadModule("/src/api/discussion-queries.ts");
      const client = new QueryClient({
        defaultOptions: { queries: { retry: false } },
      });
      const path = { ...scope, channel: "concurrency" };
      const browse = channelBrowseOptions(path, 0, { before_seq: 51 });
      const block = channelHistoryBlockOptions(path, 0, 50, true);
      const older = Promise.withResolvers();
      const pendingBlock = Promise.withResolvers();
      const startedBrowse = Promise.withResolvers();
      const startedBlock = Promise.withResolvers();
      let blockReads = 0;
      const ok = (revision, seq) => ({
        response: new globalThis.Response(),
        data: { messages: [{ id: `m${seq}`, seq, revision }], has_more: false },
      });
      t.mock.method(api, "GET", async (_route, { params, signal }) => {
        if (params.query.before_seq) {
          startedBrowse.resolve(signal);
          return older.promise;
        }
        if (++blockReads === 1) {
          startedBlock.resolve(signal);
          return pendingBlock.promise;
        }
        return ok(2, 51);
      });
      const prepend = client.fetchQuery(browse);
      const stop = new QueryObserver(client, block).subscribe(() => {});
      try {
        const [browseSignal, blockSignal] = await Promise.all([
          startedBrowse.promise,
          startedBlock.promise,
        ]);
        await refreshWorkspaceQueries(client, scope, "channels");
        assert.equal(browseSignal.aborted, false);
        assert.equal(blockSignal.aborted, true);
        older.resolve(ok(1, 50));
        pendingBlock.resolve(ok(1, 51));
        assert.equal((await prepend).messages[0].seq, 50);
        assert.equal(
          client.getQueryData(block.queryKey).messages[0].revision,
          2,
        );
        assert.equal(blockReads, 2);
      } finally {
        stop();
        older.resolve(ok(1, 50));
        pendingBlock.resolve(ok(1, 51));
        client.clear();
      }
    },
  );

  await t.test(
    "only a typed stale revision locks comment writes after attachment failures",
    async (t) => {
      const { checkCommentWrite, writeComment } = await vite.ssrLoadModule(
        "/src/api/card-comment-uploads.ts",
      );
      const { RevisionConflict } =
        await vite.ssrLoadModule("/src/api/boards.ts");
      const { ApiError, QuotaError } = await vite.ssrLoadModule(
        "/src/api/session.ts",
      );
      const conflict = (error) => ({
        response: new globalThis.Response(null, { status: 409 }),
        error,
      });
      const quota = { scope: "workspace", metric: "file_bytes", limit: 20 };
      assert.throws(
        () =>
          checkCommentWrite(
            conflict({ ...quota, code: "quota_exceeded" }),
            true,
          ),
        (error) => error instanceof QuotaError && error.quota.limit === 20,
      );
      for (const code of [
        "intent_unavailable",
        "operation_conflict",
        "payload_unavailable",
      ]) {
        assert.throws(
          () => checkCommentWrite(conflict({ code }), true),
          (error) =>
            error instanceof ApiError &&
            !(error instanceof RevisionConflict) &&
            error.code === code,
        );
      }
      for (const [code, attached] of [
        ["revision_conflict", true],
        ["stale_revision", false],
      ]) {
        assert.throws(
          () =>
            checkCommentWrite(
              conflict({ code, current_revision: 2 }),
              attached,
            ),
          (error) => error instanceof RevisionConflict && error.current === 2,
        );
      }
      const path = { ...scope, card: "card" };
      t.mock.method(api, "POST", async (route, { body }) => {
        assert.match(route, /\/cards\/\{card\}\/comments$/);
        assert.equal(body.expected_revision, 1);
        return body.upload_intent_ids
          ? conflict({ code: "intent_unavailable" })
          : { response: new globalThis.Response(null, { status: 201 }) };
      });
      const body = { body: "still writable", expected_revision: 1 };
      await assert.rejects(
        writeComment(path, { ...body, upload_intent_ids: ["intent"] }, "files"),
        (error) =>
          !(error instanceof RevisionConflict) &&
          error.code === "intent_unavailable",
      );
      await writeComment(path, body, "text");
    },
  );

  await t.test(
    "attachment DELETE uses the confirmed owner revision and surfaces a stale 409",
    async () => {
      const { removeAttachment } = await vite.ssrLoadModule(
        "/src/api/attachments.ts",
      );
      const file = {
        id: "file",
        available: true,
        can_delete: true,
        owner_kind: "channel_message",
        message_revision: 3,
      };
      const snapshot = attachmentRemoval(file);
      const latest = { ...file, message_revision: 4 };
      const requests = [];
      t.mock.method(api, "DELETE", async (route, { params }) => {
        requests.push(params);
        assert.match(route, /\/attachments\/\{id\}$/);
        return {
          response: new globalThis.Response(null, {
            status:
              params.query.expected_revision === latest.message_revision
                ? 204
                : 409,
          }),
        };
      });
      await assert.rejects(
        removeAttachment(scope, snapshot.id, snapshot.revision),
        { status: 409 },
      );
      assert.equal(attachmentConfirmationCurrent(snapshot, latest), false);
      assert.deepEqual(requests, [
        { path: { ...scope, id: file.id }, query: { expected_revision: 3 } },
      ]);
      const confirmed = attachmentRemoval(latest);
      await removeAttachment(scope, confirmed.id, confirmed.revision);
      assert.deepEqual(requests[1].query, { expected_revision: 4 });
    },
  );
});

test("attachment removal uses the live server capability and a revision-pinned confirmation in both owner kinds", () => {
  for (const [owner_kind, key] of [
    ["channel_message", "message_revision"],
    ["card_comment", "comment_revision"],
  ]) {
    const file = {
      id: "file",
      available: true,
      can_delete: true,
      owner_kind,
      [key]: 3,
    };
    assert.equal(attachmentRemoval({ ...file, can_delete: false }), undefined);
    assert.equal(attachmentRemoval({ ...file, available: false }), undefined);
    const confirmed = attachmentRemoval(file);
    assert.deepEqual(confirmed, { id: "file", revision: 3 });
    const refreshed = { ...file, [key]: 4 };
    assert.equal(attachmentConfirmationCurrent(confirmed, refreshed), false);
    assert.equal(
      attachmentConfirmationCurrent(confirmed, { ...file, can_delete: false }),
      false,
    );
    assert.equal(
      attachmentConfirmationCurrent(attachmentRemoval(refreshed), refreshed),
      true,
    );
  }
});

test("card comment file staging honors the server cap without silently dropping files", () => {
  assert.equal(commentAttachmentCap(), 32);
  const cap = commentAttachmentCap({ attachment_cap: 2 });
  assert.deepEqual(appendCommentFiles(["a"], ["b"], cap), ["a", "b"]);
  assert.equal(appendCommentFiles(["a"], ["b", "c"], cap), undefined);
  assert.equal(
    appendCommentFiles([], ["a"], commentAttachmentCap({ attachment_cap: 0 })),
    undefined,
  );
});

test("a comment reserves and uploads its whole batch with limited concurrency before a single write", async () => {
  const files = Array.from({ length: 9 }, (_, index) => ({
    name: `file-${index}`,
  }));
  let active = 0;
  let peak = 0;
  const uploaded = new Set();
  const commits = [];
  await uploadCommentBatch(
    files,
    async (_file, index) => ({ intent_id: `upload-${index}` }),
    async (_file, { intent_id }) => {
      peak = Math.max(peak, ++active);
      await Promise.resolve();
      uploaded.add(intent_id);
      active--;
    },
    async (payload) => {
      assert.equal(uploaded.size, files.length);
      commits.push(payload);
    },
    async () => assert.fail("successful intents must not be canceled"),
    new globalThis.AbortController().signal,
  );
  assert.equal(peak, 4);
  const orderedIds = files.map((_, index) => `upload-${index}`);
  assert.deepEqual(commits, [
    {
      upload_intent_ids: orderedIds,
      filenames: Object.fromEntries(
        orderedIds.map((id, index) => [id, files[index].name]),
      ),
    },
  ]);
});

test("a partial comment batch failure waits for in-flight work and cancels every acquired intent", async () => {
  const files = Array.from({ length: 6 }, (_, index) => ({
    name: `file-${index}`,
  }));
  const started = [];
  const canceled = [];
  const delayed = Promise.withResolvers();
  await assert.rejects(
    uploadCommentBatch(
      files,
      async (_file, index) => {
        started.push(index);
        if (index === 3) await delayed.promise;
        return { intent_id: String(index) };
      },
      async (_file, { intent_id }) => {
        if (intent_id === "0") {
          delayed.resolve();
          throw new Error("upload failed");
        }
      },
      async () => assert.fail("partial batches must not be committed"),
      async ({ intent_id }) => {
        canceled.push(intent_id);
      },
      new globalThis.AbortController().signal,
    ),
    /upload failed/,
  );
  assert.deepEqual(started, [0, 1, 2, 3]);
  assert.deepEqual(canceled.sort(), ["0", "1", "2", "3"]);
});

test("form limits count Unicode scalars for names and titles, UTF-8 bytes for comment bodies", () => {
  assert.equal(cardTitleLimit, 512);
  assert.equal(labelDescriptionLimit, 2_000);
  assert.equal(boardViewNameLimit, 128);
  assert.equal(commentBodyLimit, 1024 * 1024);
  for (const limit of [
    cardTitleLimit,
    labelDescriptionLimit,
    boardViewNameLimit,
  ]) {
    assert.equal(scalarCount("𠮷".repeat(limit)), limit);
    assert.equal(scalarCount("🦉".repeat(limit) + "a"), limit + 1);
  }
  assert.equal(utf8Size("🦉".repeat(commentBodyLimit / 4)), commentBodyLimit);
});

test("comment anchors fetch one targeted detail when the automatic scan reaches its cap", async (t) => {
  const { vite, root } = await lifecycleHarness(t);
  const { useCommentAnchor, useCardComments } = await vite.ssrLoadModule(
    "/src/pages/boards/CardNotes.tsx",
  );
  const { api } = await vite.ssrLoadModule("/src/api/session.ts");
  const client = new QueryClient({
    defaultOptions: { queries: { staleTime: Infinity, retry: false } },
  });
  const requests = [];
  let targetBody = "full target";
  let targetStatus = 503;
  t.mock.method(api, "GET", async (route, { params }) => {
    if (route.endsWith("/{comment}")) {
      const id = params.path.comment;
      requests.push(id);
      const status =
        id === "target"
          ? targetStatus
          : id === "denied"
            ? 403
            : id === "missing"
              ? 404
              : 200;
      return {
        response: new globalThis.Response(null, { status }),
        ...(status === 200 && {
          data: {
            id,
            body: targetBody,
            revision: 2,
            ...(id === "deleted" && { deleted_at: "2026-01-01T00:00:00Z" }),
          },
        }),
      };
    }
    const page = Number(params.query.cursor ?? 1);
    requests.push(page);
    return {
      response: new globalThis.Response(),
      data: {
        items: [{ id: `entry-${page}` }],
        ...(page < 12 && { next_cursor: String(page + 1) }),
      },
    };
  });
  let latest;
  function Probe({ card, anchor }) {
    const comments = useCardComments(scope, card);
    latest = useCommentAnchor({ ...scope, card }, anchor, comments);
    return null;
  }
  const render = (anchor) =>
    createElement(
      QueryClientProvider,
      { client },
      createElement(Probe, { key: anchor, card: anchor, anchor }),
    );
  async function flushUntil(settled) {
    for (let step = 0; step < 50 && !settled(); step++)
      await act(async () => nextTask());
  }
  try {
    for (const anchor of ["target", "denied", "missing", "deleted"]) {
      requests.length = 0;
      await act(async () => root.render(render(anchor)));
      await flushUntil(() => latest.unavailable || !!latest.error);
      assert.deepEqual(requests, [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, anchor]);
      assert.deepEqual(
        latest.entries.map(({ id }) => id),
        Array.from({ length: 11 }, (_, i) => `entry-${i + 1}`),
      );
      assert.equal(latest.found, false);
      assert.equal(latest.pinned, undefined);
      assert.equal(latest.unavailable, anchor !== "target");
      assert.equal(latest.error?.status, anchor === "target" ? 503 : undefined);
      if (anchor === "target") {
        requests.length = 0;
        targetStatus = 200;
        await act(async () => latest.retry());
        await flushUntil(() => latest.found);
        assert.deepEqual(requests, [anchor]);
        assert.equal(latest.found, true);
        assert.equal(latest.pinned?.body, "full target");
        assert.equal(latest.error, null);
        targetBody = "edited target";
        await act(async () =>
          refreshWorkspaceQueries(client, scope, "board:board"),
        );
        await flushUntil(() => latest.pinned?.body === "edited target");
        assert.equal(latest.pinned?.body, "edited target");
      }
    }
  } finally {
    await act(async () => root.unmount());
    client.clear();
  }
});

test(
  "switching or unmounting the inspector cancels its shared attachment operation",
  { timeout: 10_000 },
  async (t) => {
    let session = {
      account_id: "alex",
      csrf_token: "original-proof",
      organizations: [],
    };
    const external = [];
    const aReady = Promise.withResolvers();
    const aFirstReservation = Promise.withResolvers();
    const bReady = Promise.withResolvers();
    const bFinish = Promise.withResolvers();
    const { vite, root } = await lifecycleHarness(t, {
      fetch: async (request, options) => {
        const url = new URL(request.url ?? request);
        if (url.pathname.endsWith("/auth/session")) {
          return globalThis.Response.json(session);
        }
        external.push({ url: url.href, signal: options.signal });
        const isB = url.pathname.startsWith("/B-");
        if (isB) bReady.resolve();
        else if (external.length === 3) aReady.resolve();
        return new Promise((_, reject) => {
          options.signal.addEventListener(
            "abort",
            async () => {
              if (isB) await bFinish.promise;
              reject(options.signal.reason);
            },
            { once: true },
          );
        });
      },
    });
    const { useCardCommentUploads } = await vite.ssrLoadModule(
      "/src/pages/boards/useCardCommentUploads.ts",
    );
    const { uploadCardComment } = await vite.ssrLoadModule(
      "/src/api/card-comment-uploads.ts",
    );
    const { api, queryClient, revalidateSession } = await vite.ssrLoadModule(
      "/src/api/session.ts",
    );
    await revalidateSession();
    const reservations = [];
    const canceled = [];
    const commits = [];
    const lateReservation = Promise.withResolvers();
    t.mock.method(api, "POST", async (route, options) => {
      if (!route.endsWith("/upload-intents")) {
        commits.push(options);
        return { response: new globalThis.Response(null, { status: 200 }) };
      }
      const card = options.params.path.card;
      const index = Number(options.body.operation_id.split("-").at(-1));
      const id = `${card}-${index}`;
      reservations.push({ id, options });
      if (id === "A-0") {
        aFirstReservation.resolve();
        await lateReservation.promise;
      }
      return {
        response: new globalThis.Response(null, { status: 201 }),
        data: {
          intent_id: id,
          upload: {
            kind: "s3",
            url: `https://storage.test/${id}`,
            checksum_sha256: "sha",
          },
        },
      };
    });
    t.mock.method(api, "DELETE", async (_route, options) => {
      canceled.push(options);
      return { response: new globalThis.Response(null, { status: 204 }) };
    });
    let uploads;
    function InspectorProbe({ card }) {
      uploads = useCardCommentUploads(scope, card, "alex", true);
      return null;
    }
    let mounted = true;
    try {
      const render = async (card) =>
        act(async () => root.render(createElement(InspectorProbe, { card })));
      const file = (index) =>
        new globalThis.File([`file ${index}`], `file-${index}.txt`);
      const start = (card, files) =>
        uploads.run((signal) =>
          uploadCardComment({ ...scope, card }, "alex", 7, files, signal),
        );
      await render("A");
      let a;
      await act(async () => {
        a = start(
          "A",
          Array.from({ length: 6 }, (_, index) => file(index)),
        );
        // Checksums finish independently: three uploads can start before A-0 reserves.
        await Promise.all([aReady.promise, aFirstReservation.promise]);
        // The other entry point cannot dispatch a second cohort while this one is active.
        await uploads.run(async () =>
          assert.fail("a second entry point bypassed the shared slot"),
        );
      });
      assert.equal(uploads.busy, true);
      assert.equal(reservations.length, 4);
      assert.equal(
        new Set(
          reservations.map(
            ({ options }) => options.params.header["Idempotency-Key"],
          ),
        ).size,
        1,
      );
      assert.equal(
        new Set(reservations.map(({ options }) => options.body.operation_id))
          .size,
        4,
      );
      assert.ok(
        reservations.every(
          ({ options }) => options.body.expected_revision === 7,
        ),
      );
      await render("B");
      assert.ok(external.every(({ signal }) => signal.aborted));
      lateReservation.resolve();
      await a;
      assert.equal(reservations.length, 4);
      assert.equal(external.length, 3);
      assert.equal(commits.length, 0);
      assert.deepEqual(
        canceled.map(({ params }) => params.path.intent).sort(),
        ["A-0", "A-1", "A-2", "A-3"],
      );
      assert.ok(
        canceled.every(
          ({ headers, params }) =>
            headers["x-owlspace-csrf"] === "original-proof" &&
            params.path.card === "A",
        ),
      );

      // Unmount during both a checksum and a PUT; switch account before the PUT settles.
      const checksum = Promise.withResolvers();
      let b;
      await act(async () => {
        b = start("B", [
          file(0),
          { name: "slow.txt", arrayBuffer: () => checksum.promise },
        ]);
        await bReady.promise;
      });
      await act(async () => root.unmount());
      mounted = false;
      assert.ok(external.at(-1).signal.aborted);
      session = {
        account_id: "morgan",
        csrf_token: "new-proof",
        organizations: [],
      };
      await revalidateSession();
      checksum.resolve(new Uint8Array([1]).buffer);
      bFinish.resolve();
      await b;
      assert.deepEqual(reservations.map(({ id }) => id).sort(), [
        "A-0",
        "A-1",
        "A-2",
        "A-3",
        "B-0",
      ]);
      assert.equal(commits.length, 0);
      assert.equal(
        canceled.length,
        4,
        "the old upload must not delete using the new session",
      );
    } finally {
      if (mounted) await act(async () => root.unmount());
      lateReservation.resolve();
      bFinish.resolve();
      queryClient.clear();
    }
  },
);

test(
  "discussion revalidation retains the reviewed revision, locks writes and offers list retry on 409",
  { timeout: 10_000 },
  async (t) => {
    const { vite, root } = await lifecycleHarness(t);
    const { ApiError, queryClient } = await vite.ssrLoadModule(
      "/src/api/session.ts",
    );
    const { useDiscussionBody } = await vite.ssrLoadModule(
      "/src/components/DiscussionBodyActions.tsx",
    );
    const key = discussionDetailKey(scope, "channels", "thread", summary, 0);
    let current;
    let payload = Promise.resolve(full);
    const fetchDetail = () => payload;
    let refreshes = 0;
    const refresh = async () => {
      if (++refreshes === 1) throw new ApiError(503);
    };
    function Probe() {
      current = useDiscussionBody({
        scope,
        domain: "channels",
        owner: "thread",
        summary,
        deleted: false,
        fetchDetail,
        refresh,
      });
      return null;
    }
    const render = () =>
      createElement(
        QueryClientProvider,
        { client: queryClient },
        createElement(Probe),
      );
    const settle = () =>
      act(async () => {
        await nextTask(0);
      });
    async function refetch(perform) {
      let request;
      await act(async () => {
        request = queryClient.invalidateQueries({ queryKey: key, exact: true });
      });
      await settle();
      await act(async () => {
        perform();
        await request;
      });
      await settle();
    }
    try {
      await act(async () => root.render(render()));
      await act(async () => current.load());
      await settle();
      assert.deepEqual(current.complete, full);
      const background = Promise.withResolvers();
      payload = background.promise;
      await refetch(() => {
        assert.deepEqual(
          current.reviewed,
          full,
          "the open dialog can keep its existing form instance",
        );
        assert.equal(
          current.complete,
          undefined,
          "writes stay disabled while reauthorizing",
        );
        background.resolve(full);
      });
      assert.deepEqual(current.complete, full);
      const conflict = Promise.withResolvers();
      payload = conflict.promise;
      await refetch(() => conflict.reject(new ApiError(409)));
      assert.equal(current.reviewed, undefined);
      assert.equal(current.complete, undefined);
      assert.equal(current.error.status, 503);
      assert.equal(refreshes, 1);
      await act(async () => current.reloadList());
      assert.equal(refreshes, 2);
      assert.equal(current.error, null);
    } finally {
      await act(async () => root.unmount());
      queryClient.clear();
    }
  },
);

async function settleFailure(queryClient, queryKey, status, submit) {
  const settled = Promise.withResolvers();
  const stop = queryClient.getQueryCache().subscribe(({ type }) => {
    if (type !== "updated") return;
    const entry = queryClient.getQueryData(queryKey)?.entries[0];
    if (entry?.failure?.error?.status === status) settled.resolve(entry);
  });
  try {
    await act(async () => {
      submit();
      await settled.promise;
    });
    return settled.promise;
  } finally {
    stop();
  }
}

test("the outbox unlocks drafts immediately, retries the same request, and publishes receipts before background refresh", async (t) => {
  const { vite, root } = await lifecycleHarness(t, {
    fetch: async () =>
      globalThis.Response.json({
        account_id: "alex",
        csrf_token: "test",
        organizations: [],
      }),
  });
  const { useChannelComposer } = await vite.ssrLoadModule(
    "/src/pages/discussions/useChannelComposer.ts",
  );
  const { api, queryClient, revalidateSession } = await vite.ssrLoadModule(
    "/src/api/session.ts",
  );
  const { channelAcknowledgments } = await vite.ssrLoadModule(
    "/src/api/discussion-queries.ts",
  );
  await revalidateSession();
  const requests = [];
  const first = Promise.withResolvers();
  const refresh = Promise.withResolvers();
  const path = { ...scope, channel: "thread" };
  const cacheKey = channelAcknowledgments(path, 0).queryKey;
  const { channelOutbox } = await vite.ssrLoadModule(
    "/src/api/channel-outbox.ts",
  );
  const outboxKey = channelOutbox(path, 0).queryKey;
  t.mock.method(queryClient, "invalidateQueries", () => refresh.promise);
  t.mock.method(api, "POST", async (_route, options) => {
    requests.push(options);
    if (requests.length === 1) return first.promise;
    if (requests.length === 2)
      return {
        response: globalThis.Response.json({}),
        data: {
          id: "posted",
          channel_id: path.channel,
          message: {
            id: "posted",
            channel_id: path.channel,
            seq: 52,
            revision: 1,
            body: "@Robin hello",
          },
        },
      };
    if (requests.length === 3) {
      assert.equal(queryClient.getQueryData(cacheKey)[0].id, "posted");
      return { response: globalThis.Response.json({}), data: { id: "second" } };
    }
    return {
      response: new globalThis.Response(null, { status: 409 }),
      error: { error: "stale_thread_epoch" },
    };
  });
  let editor;
  const messages = new Map([["parent", { id: "parent", thread_epoch: 3 }]]);
  function Probe({ canSend, epoch, channel }) {
    editor = useChannelComposer(
      { ...scope, channel },
      "alex",
      canSend,
      epoch,
      messages,
      0,
    );
    return null;
  }
  const mount = (canSend, epoch = 3, channel = "thread") =>
    act(() =>
      root.render(
        createElement(
          QueryClientProvider,
          { client: queryClient },
          createElement(Probe, { key: channel, canSend, epoch, channel }),
        ),
      ),
    );
  try {
    await mount(true);
    await act(() => {
      editor.setDraft("@Robin hello");
      editor.setReplyId("parent");
      editor.setMentions([
        { kind: "agent", id: "robin", label: "Robin", start: 0 },
      ]);
    });
    await act(() => editor.send());
    assert.equal(requests.length, 1);
    assert.equal(editor.draft, "");
    assert.equal(editor.entries[0].body.body, "@Robin hello");
    assert.equal(editor.entries[0].sending, true);
    await act(() => editor.setDraft("second draft"));
    await act(() => editor.send());
    assert.equal(
      requests.length,
      1,
      "the second message waits for the first response",
    );
    await mount(true, 3, "other");
    assert.deepEqual(editor.entries, []);
    await act(async () => {
      first.reject(new TypeError("response lost"));
    });
    await mount(false);
    assert.equal(editor.entries[0].failure.uncertain, true);
    assert.equal(editor.entries[1].body.body, "second draft");
    await act(() => editor.retry(editor.entries[0]));
    assert.equal(
      requests.length,
      1,
      "lost write permission disallows a replay",
    );
    await mount(true);
    await act(() => editor.setDraft("untouched draft"));
    await act(() => editor.retry(editor.entries[0]));
    assert.equal(requests.length, 3, "refresh cannot hold up the next message");
    assert.deepEqual(requests[0], requests[1]);
    assert.notEqual(
      requests[0].params.header["Idempotency-Key"],
      requests[2].params.header["Idempotency-Key"],
    );
    assert.deepEqual(requests[1].body, {
      expected_thread_epoch: 3,
      reply_to_message_id: "parent",
      body: "@Robin hello",
      mentioned_account_ids: [],
      mentioned_agent_ids: ["robin"],
    });
    assert.deepEqual(
      editor.entries.map(({ failure, key }) => ({
        error: failure?.error,
        key,
      })),
      [],
    );
    assert.equal(editor.draft, "untouched draft");
    messages.clear();
    await mount(true, 4);
    await act(() => editor.setReplyId("parent"));
    await act(() => editor.send());
    assert.equal(requests.length, 3, "a new post cannot target an old reply");
    await act(() => {
      editor.setReplyId(undefined);
      editor.setDraft("stale thread");
    });
    const conflict = await settleFailure(queryClient, outboxKey, 409, () =>
      editor.send(),
    );
    assert.equal(requests.length, 4);
    assert.equal(conflict.failure.error.status, 409);
    assert.equal(conflict.failure.uncertain, false);
    await act(() => editor.retry(editor.entries[0]));
    assert.equal(requests.length, 4, "a definitive conflict is not replayed");
    await act(() => editor.restore(editor.entries[0]));
    assert.equal(editor.draft, "stale thread");
    assert.deepEqual(editor.entries, []);
    await mount(true, 4, "other");
    assert.equal(editor.draft, "");
    assert.equal(editor.replyId, undefined);
  } finally {
    refresh.resolve();
    await act(() => root.unmount());
    queryClient.clear();
  }
});

test(
  "a replay conflict releases the attachment and restores the draft after an uncertain send",
  { timeout: 30_000 },
  replayConflictRestoresDraft,
);

async function replayConflictRestoresDraft(t) {
  const { vite, root } = await lifecycleHarness(t, {
    fetch: async () =>
      globalThis.Response.json({
        account_id: "alex",
        csrf_token: "test",
        organizations: [],
      }),
  });
  const { useChannelComposer } = await vite.ssrLoadModule(
    "/src/pages/discussions/useChannelComposer.ts",
  );
  const { api, queryClient, revalidateSession } = await vite.ssrLoadModule(
    "/src/api/session.ts",
  );
  await revalidateSession();
  const path = { ...scope, channel: "thread" };
  const { channelOutbox } = await vite.ssrLoadModule(
    "/src/api/channel-outbox.ts",
  );
  const { queryKey } = channelOutbox(path, 0);
  const intent = "attachment-intent";
  const file = new globalThis.File(["the report"], "report.txt", {
    type: "text/plain",
  });
  const posts = [];

  const reserve = t.mock.fn();
  const refresh = t.mock.method(
    queryClient,
    "invalidateQueries",
    async () => {},
  );
  t.mock.method(api, "POST", async (route, options) => {
    if (route.endsWith("/upload-intents")) {
      reserve(options);
      return {
        response: globalThis.Response.json({}),
        data: { intent_id: intent, upload: { kind: "local" } },
      };
    }
    assert.ok(route.endsWith("/messages"));
    posts.push(options);
    return posts.length === 1
      ? { response: new globalThis.Response(null, { status: 503 }) }
      : {
          response: new globalThis.Response(null, { status: 409 }),
          error: { error: "stale_thread_epoch" },
        };
  });
  const put = t.mock.method(api, "PUT", async () => ({
    response: new globalThis.Response(null, { status: 204 }),
  }));
  const remove = t.mock.method(api, "DELETE", async () => ({
    response: new globalThis.Response(null, { status: 204 }),
  }));

  let editor;
  const messages = new Map();
  function Probe({ epoch }) {
    editor = useChannelComposer(path, "alex", true, epoch, messages, 0);
    return null;
  }
  const mount = (epoch) =>
    act(() =>
      root.render(
        createElement(
          QueryClientProvider,
          { client: queryClient },
          createElement(Probe, { epoch }),
        ),
      ),
    );
  try {
    await mount(3);
    await act(() => {
      editor.setDraft("Draft with attachment");
      editor.setFile(file);
    });
    const unconfirmed = await settleFailure(queryClient, queryKey, 503, () =>
      editor.send(),
    );
    assert.equal(unconfirmed.failure.uncertain, true);
    assert.equal(unconfirmed.intent, intent);
    assert.equal(remove.mock.callCount(), 0);

    await mount(4);
    // The outbox settles the conflict after cancelling the upload intent.
    const conflict = await settleFailure(queryClient, queryKey, 409, () =>
      editor.retry(unconfirmed),
    );
    assert.deepEqual(
      posts,
      [posts[0], posts[0]],
      "replay resends the exact epoch, key, and attachment reference",
    );
    assert.equal(posts[1].body.expected_thread_epoch, 3);
    assert.deepEqual(posts[1].body.upload_intent_ids, [intent]);
    assert.equal(reserve.mock.callCount(), 1);
    assert.equal(put.mock.callCount(), 1);
    assert.equal(remove.mock.callCount(), 1);
    assert.deepEqual(remove.mock.calls[0].arguments, [
      "/api/browser/organizations/{org}/workspaces/{workspace}/channels/{channel}/messages/upload-intents/{intent}",
      { params: { path: { ...path, intent } } },
    ]);
    assert.equal(conflict.failure.uncertain, false);
    assert.equal(conflict.intent, undefined);
    assert.ok(refresh.mock.callCount() > 0);
    await act(() => editor.restore(conflict));
    assert.deepEqual(queryClient.getQueryData(queryKey).entries, []);
    assert.equal(editor.draft, "Draft with attachment");
    assert.equal(editor.file, file);
  } finally {
    await act(() => root.unmount());
    queryClient.clear();
  }
}

test("acknowledgments merge by ID and sequence without replacing a newer edit or deletion", () => {
  const ack = { id: "ours", seq: 52, revision: 1, body: "original" };
  const changed = { ...ack, revision: 2, body: "edited" };
  const concurrent = { id: "other", seq: 51, revision: 1, body: ack.body };
  assert.deepEqual(acknowledgedHistory([concurrent], [ack]), [concurrent, ack]);
  assert.deepEqual(acknowledgedHistory([concurrent, ack], [ack]), [
    concurrent,
    ack,
  ]);
  assert.deepEqual(acknowledgedHistory([concurrent, changed], [ack]), [
    concurrent,
    changed,
  ]);
  const deleted = { ...changed, deleted_at: "2026-12-28" };
  assert.deepEqual(acknowledgedHistory([concurrent, deleted], [ack]), [
    concurrent,
    deleted,
  ]);
});

test("mention queries follow the caret and editing a chosen token drops only its structured reference", () => {
  const human = { id: "human", kind: "human", label: "Alex Chen", start: 0 };
  const agent = { id: "agent", kind: "agent", label: "Atlas", start: 11 };
  assert.deepEqual(mentionQuery("Hello @Alx there", 9, 9, []), {
    start: 6,
    end: 10,
    prefix: "Al",
  });
  assert.deepEqual(mentionQuery("你好 @", 4, 4, []), {
    start: 3,
    end: 4,
    prefix: "",
  });
  assert.equal(mentionQuery("a@example.com", 9, 9, []), null);
  assert.equal(mentionQuery("@Alex Chen @Atlas", 6, 6, [human, agent]), null);
  assert.equal(
    mentionQuery("@Alex C", 7, 7, [{ ...human, label: "Alex" }]),
    null,
    "typing after a chosen mention cannot replace its already-anchored @",
  );
  assert.deepEqual(
    rebaseMentions("@Alex Chen @Atlas", "@Alex @Atlas", [human, agent], 5),
    [{ ...agent, start: 6 }],
  );
  assert.deepEqual(
    rebaseMentions(
      "@Alex Chen @Atlas",
      "Hi @Alex Chen @Atlas",
      [human, agent],
      3,
    ),
    [
      { ...human, start: 3 },
      { ...agent, start: 14 },
    ],
  );
  const one = { ...agent, start: 0 };
  const two = { ...agent, start: 7, id: "different-id-same-name" };
  assert.deepEqual(rebaseMentions("@Atlas @Atlas", "@Atlas", [one, two], 0), [
    { ...two, start: 0 },
  ]);
});

test("a private responder is identified as a new member until it joins, and managers-only checks its role", async (t) => {
  const { vite, root } = await lifecycleHarness(t);
  const { ResponderField } = await vite.ssrLoadModule(
    "/src/pages/discussions/Settings.tsx",
  );
  const render = (members, managersOnly = false) =>
    renderToStaticMarkup(
      createElement(ResponderField, {
        privateRoom: true,
        people: {
          fleet: [],
          agents: [{ name: "Robin", agent_id: "r", response_eligible: true }],
        },
        value: "r",
        channel: { members },
        managersOnly,
        change: () => {},
        disabled: false,
      }),
    );
  assert.match(render([]), /will join the private Channel/);
  const member = { agent_id: "r", role: "member" };
  assert.doesNotMatch(render([member]), /will join the private Channel/);
  assert.match(render([member], true), /Unavailable/);
  assert.doesNotMatch(
    render([{ ...member, role: "manager" }], true),
    /Unavailable/,
  );
  await act(async () => root.unmount());
});

test("safe discussion Markdown renders GFM and retains card chips without loading untrusted HTML or images", async (t) => {
  const { vite } = await lifecycleHarness(t);
  const { SafeMarkdown } = await vite.ssrLoadModule(
    "/src/components/SafeMarkdown.tsx",
  );
  const body = [
    "# Main #123",
    "## Next #123",
    "### Detail #123",
    "Plain #123 and **bold #123**, *italic #123*, ~~old #123~~, `code #123`, and ~literal~.",
    "> Quote #123",
    "- List #123\n- [x] Done #123\n- [ ] To do",
    "1. First\n2. Second",
    "```text\n#123\n```",
    "https://example.test/docs and https://owlspace.test/cards/by-number/123#message-note",
    "---",
    "| Header #123 | Count |\n| --- | ---: |\n| Cell #123 | 8 |",
    '<div id="raw-html">Skipped</div>',
    'Before <img src="https://example.test/raw.png" onerror="alert(1)"> ![image alternative](https://example.test/remote.png)',
    "[unsafe](javascript:bad) [data](data:text/plain,unsafe) [email](mailto:help@example.test)",
  ].join("\n\n");
  const markup = renderToStaticMarkup(
    createElement(
      MemoryRouter,
      {},
      createElement(SafeMarkdown, {
        body,
        linked: [
          { card_id: "card", card_number: 123, title: "Close the loop" },
        ],
        cardLink: (id) => `/cards/${id}`,
      }),
    ),
  );
  for (const [tag, label] of [
    ["h1", "Main"],
    ["h2", "Next"],
    ["h3", "Detail"],
    ["p", "Plain"],
    ["strong", "bold"],
    ["em", "italic"],
    ["del", "old"],
    ["p", "Quote"],
    ["li", "List"],
    ["th", "Header"],
    ["td", "Cell"],
  ]) {
    assert.match(
      markup,
      new RegExp(
        `<${tag}>${label} <span><a class="inline-card-link"[^>]*href="/cards/card"`,
      ),
    );
  }
  assert.match(markup, /<blockquote>\n<p>Quote /);
  assert.match(markup, /<code>code #123<\/code>/);
  assert.match(
    markup,
    /<pre><code class="language-text">#123\n<\/code><\/pre>/,
  );
  assert.match(markup, /~literal~/);
  assert.match(markup, /<ol>\n<li>First<\/li>\n<li>Second<\/li>/);
  assert.match(
    markup,
    /class="task-list-item"><input[^>]*type="checkbox"[^>]*disabled=""[^>]*checked=""/,
  );
  assert.match(
    markup,
    /class="task-list-item"><input[^>]*type="checkbox"[^>]*disabled=""\/> To do/,
  );
  assert.match(markup, /<hr\/>/);
  assert.match(markup, /class="safe-markdown-table"><table>/);
  assert.match(markup, /<td data-align="right">8<\/td>/);
  assert.match(markup, /href="https:\/\/example.test\/docs"/);
  assert.match(
    markup,
    /class="inline-card-link"[^>]*href="\/cards\/card#message-note"/,
  );
  assert.match(markup, /href="mailto:help@example.test"/);
  assert.match(markup, /<span>image alternative<\/span>/);
  assert.match(markup, /<span>unsafe<\/span> <span>data<\/span>/);
  assert.doesNotMatch(
    markup,
    /raw-html|<img|raw\.png|remote\.png|href="(?:javascript|data):| style=/,
  );
});
