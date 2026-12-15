import assert from "node:assert/strict";
import { test } from "node:test";
import { setTimeout as nextTask } from "node:timers/promises";
import { fileURLToPath, URL } from "node:url";
import { QueryClientProvider } from "@tanstack/react-query";
import { act, createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { MemoryRouter } from "react-router";
import { createServer } from "vite";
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
  const render = (body) =>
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
          }),
        ),
      ),
    );
  const projected = render({});
  assert.match(projected, /Load full content/);
  assert.match(projected, /<button[^>]*disabled[^>]*>Copy full text<\/button>/);
  assert.match(projected, /<button[^>]*aria-label="Link Card"[^>]*disabled/);
  assert.match(
    projected,
    /<button[^>]*aria-label="Create Card from Message"[^>]*disabled/i,
  );
  assert.doesNotMatch(projected, /full body/);
  const untruncated = render({ body_truncated: false });
  assert.match(
    untruncated,
    /<button(?:(?!disabled)[^>])*>Copy full text<\/button>/,
  );
  assert.doesNotMatch(untruncated, /Load full content/);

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
      assert.match(
        renderComment(false),
        /<button(?:(?!disabled)[^>])*>Edit comment<\/button>/,
      );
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

async function lifecycleHarness(t, extra = {}) {
  // Render a null React probe: only the root's event setup needs a host container.
  const noop = () => {};
  const document = {
    nodeType: 9,
    baseURI: "https://owlspace.test/",
    activeElement: null,
    addEventListener: noop,
    removeEventListener: noop,
  };
  const window = {
    document,
    HTMLIFrameElement: class {},
    addEventListener: noop,
    removeEventListener: noop,
  };
  document.defaultView = window;
  for (const [name, value] of Object.entries({
    document,
    window,
    location: { origin: "https://owlspace.test" },
    BroadcastChannel: undefined,
    IS_REACT_ACT_ENVIRONMENT: true,
    ...extra,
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
  const { createRoot } = await import("react-dom/client");
  const root = createRoot({
    nodeType: 1,
    nodeName: "DIV",
    tagName: "DIV",
    ownerDocument: document,
    addEventListener: noop,
    removeEventListener: noop,
  });
  return { vite, root };
}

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
      if (id === "A-0") await lateReservation.promise;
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
        await aReady.promise;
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
