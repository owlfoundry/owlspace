import assert from "node:assert/strict";
import { test } from "node:test";
import {
  agentDmUnavailable,
  existingAgentDm,
} from "../src/pages/fleet/agent-dm.ts";
import {
  InfiniteQueryObserver,
  QueryClient,
  QueryObserver,
} from "@tanstack/react-query";
import {
  earlierHistoryCursor,
  laterHistoryCursor,
  historyEntries,
  initialHistoryCursor,
  shareHistoryWindow,
} from "../src/api/channel-history.ts";
import {
  discussionAuthor,
  mentionFields,
  mentionKey,
  mentionRefs,
} from "../src/api/discussion-identity.ts";
import { inboxNoticeAnchor } from "../src/api/inbox-links.ts";
import { workspaceRoleFallback } from "../src/api/membership-fallback.ts";
import { completeSetup, setupQueryKey } from "../src/api/setup-cache.ts";
import { workspaceKey } from "../src/api/workspace-cache.ts";
import { refreshWorkspaceQueries } from "../src/api/realtime-policy.ts";
import {
  inboxWorkspace,
  readRecentWorkspace,
  recentWorkspaceKey,
  blockAgentContextNavigation,
} from "../src/routes.ts";

test("setup completion immediately enables login on the same fresh QueryClient", async () => {
  for (const status of [201, 404, 409]) {
    const client = new QueryClient({
      defaultOptions: { queries: { staleTime: 15_000 } },
    });
    client.setQueryData(setupQueryKey, true);
    await completeSetup(client, status);
    const login = new QueryObserver(client, { queryKey: setupQueryKey });
    assert.equal(login.getCurrentResult().data, status === 409);
    assert.equal(login.getCurrentResult().isStale, false);
    client.clear();
  }
});

test("an in-flight setup probe cannot overwrite successful initialization", async () => {
  const client = new QueryClient();
  const staleProbe = Promise.withResolvers();
  const fetch = client.fetchQuery({
    queryKey: setupQueryKey,
    queryFn: () => staleProbe.promise,
  });
  const settled = fetch.catch(() => undefined);
  await completeSetup(client, 201);
  staleProbe.resolve(true);
  await settled;
  assert.equal(client.getQueryData(setupQueryKey), false);
  client.clear();
});

test("a human comment is identified and owned by its account even with a principal", () => {
  const comment = { author_account_id: "me", author_principal_id: "principal" };
  assert.deepEqual(discussionAuthor(comment, "me"), {
    kind: "human",
    id: "me",
    own: true,
  });
  assert.equal(discussionAuthor(comment, "another").own, false);
  assert.deepEqual(
    discussionAuthor({ author_principal_id: "agent" }, "agent"),
    { kind: "agent", id: "agent", own: false },
  );
});

test("editing keeps both sets of mention IDs unless explicitly removed", () => {
  const existing = {
    mentioned_account_ids: ["human-annette"],
    mentioned_agent_ids: ["agent-ann", "agent-annette"],
  };
  const refs = mentionRefs(existing);
  assert.deepEqual(mentionFields(refs), existing);
  // Text such as @Annette never selects the distinct Ann ID.
  assert.deepEqual(mentionFields([{ kind: "human", id: "human-annette" }]), {
    mentioned_account_ids: ["human-annette"],
    mentioned_agent_ids: [],
  });
  assert.deepEqual(
    mentionFields(refs.filter((ref) => mentionKey(ref) !== "agent:agent-ann")),
    {
      mentioned_account_ids: ["human-annette"],
      mentioned_agent_ids: ["agent-annette"],
    },
  );
});

test("history starts at the latest tail, prepends by first sequence, then catches up after the last sequence", async () => {
  const client = new QueryClient();
  let end = 200;
  const requests = [];
  const query = new InfiniteQueryObserver(client, {
    queryKey: ["channel"],
    initialPageParam: initialHistoryCursor,
    structuralSharing: shareHistoryWindow,
    getPreviousPageParam: earlierHistoryCursor,
    getNextPageParam: laterHistoryCursor,
    queryFn: async ({ pageParam }) => {
      requests.push(pageParam);
      const max = pageParam?.before_seq ? pageParam.before_seq - 1 : end;
      const first =
        pageParam?.after_seq === undefined
          ? Math.max(1, max - 49)
          : pageParam.after_seq + 1;
      const last = Math.min(max, first + 49);
      return {
        messages: Array.from(
          { length: Math.max(0, last - first + 1) },
          (_, i) => ({ seq: first + i }),
        ),
        has_earlier: first > 1,
        has_more: pageParam?.after_seq !== undefined && last < end,
      };
    },
  });
  const range = (result) => {
    const entries = historyEntries(result.data.pages);
    return [
      entries[0].seq,
      entries.at(-1).seq,
      new Set(entries.map(({ seq }) => seq)).size,
    ];
  };
  assert.deepEqual(range(await query.refetch()), [151, 200, 50]);
  assert.deepEqual(range(await query.fetchPreviousPage()), [101, 200, 100]);
  end++;
  assert.deepEqual(range(await query.fetchNextPage()), [101, 201, 101]);
  assert.deepEqual(requests, [null, { before_seq: 151 }, { after_seq: 200 }]);
  end++;
  assert.deepEqual(range(await query.refetch()), [101, 202, 102]);
  assert.deepEqual(requests.slice(3), [
    { before_seq: 151 },
    { after_seq: 150 },
    { after_seq: 200 },
  ]);
  client.clear();
});

test("comment refresh skips superseded detail and attachments of deleted comments", async () => {
  const client = new QueryClient();
  const scope = { org: "org", workspace: "workspace" };
  const comments = workspaceKey(scope, "cards", "card", "comments", 0);
  const details = workspaceKey(
    scope,
    "cards",
    "card",
    "discussion-detail",
    "comment",
    1,
    0,
  );
  const attachments = workspaceKey(
    scope,
    "cards",
    "card",
    "attachments",
    "comment",
    0,
  );
  const data = (revision, deleted_at) => ({
    pages: [{ items: [{ id: "comment", revision, deleted_at }] }],
  });
  client.setQueryData(comments, data(1));
  client.setQueryData(details, { id: "comment", revision: 1 });
  let revision = 1;
  let detailsReads = 0;
  let attachmentReads = 0;
  let deletedAt;
  client.setQueryData(attachments, []);
  const attachmentQuery = new QueryObserver(client, {
    queryKey: attachments,
    staleTime: Infinity,
    queryFn: async () => {
      attachmentReads++;
      return [];
    },
  });
  const commentQuery = new QueryObserver(client, {
    queryKey: comments,
    staleTime: Infinity,
    queryFn: async () => data(revision, deletedAt),
  });
  const detailQuery = new QueryObserver(client, {
    queryKey: details,
    staleTime: Infinity,
    queryFn: async () => {
      detailsReads++;
      return { id: "comment", revision: 1 };
    },
  });
  const stop = [
    commentQuery.subscribe(() => {}),
    detailQuery.subscribe(() => {}),
    attachmentQuery.subscribe(() => {}),
  ];
  await refreshWorkspaceQueries(client, scope);
  assert.equal(detailsReads, 1);
  revision = 2;
  await refreshWorkspaceQueries(client, scope);
  assert.deepEqual(client.getQueryData(comments), data(2));
  assert.equal(detailsReads, 1);
  assert.equal(attachmentReads, 2);
  deletedAt = "2026-12-16T00:00:00Z";
  await refreshWorkspaceQueries(client, scope);
  assert.deepEqual(client.getQueryData(comments), data(2, deletedAt));
  assert.equal(attachmentReads, 2);
  stop.forEach((unsubscribe) => unsubscribe());
  client.clear();
});

test("explicit viewer removal warns when organization fallback grants write", () => {
  assert.deepEqual(workspaceRoleFallback("write", "viewer", "member"), {
    effective: "write",
    increasesAccess: true,
  });
  assert.deepEqual(workspaceRoleFallback("write", "viewer", "viewer"), {
    effective: "read",
    increasesAccess: false,
  });
  assert.deepEqual(workspaceRoleFallback("write", "viewer"), {
    effective: "unknown",
    increasesAccess: true,
  });
  for (const access of ["none", "read"]) {
    assert.deepEqual(workspaceRoleFallback(access, "viewer"), {
      effective: "unknown",
      increasesAccess: false,
    });
  }
  assert.deepEqual(workspaceRoleFallback("none", "member", "member"), {
    effective: "none",
    increasesAccess: false,
  });
  assert.deepEqual(workspaceRoleFallback("none", "viewer", "admin"), {
    effective: "admin",
    increasesAccess: false,
  });
});

test("Inbox anchors open the entity, not the event deduplication ID", () => {
  const message = {
    anchor_kind: "channel",
    source_kind: "message",
    source_id: "message-edited-event",
    message_id: "message",
  };
  const comment = {
    anchor_kind: "card",
    source_kind: "card",
    source_id: "comment-created-event",
    comment_id: "comment",
  };
  assert.equal(inboxNoticeAnchor(message), "?message=message");
  assert.equal(inboxNoticeAnchor({ ...message, message_id: null }), "");
  assert.equal(inboxNoticeAnchor(comment), "#comment-comment");
  assert.equal(inboxNoticeAnchor({ ...comment, comment_id: null }), "");
  const gate = { ...comment, gate_id: "gate" };
  assert.equal(inboxNoticeAnchor(gate), "#blocking-gate");
  assert.equal(
    inboxNoticeAnchor({ ...gate, resolved_at: "2026-01-01T12:00:00Z" }),
    "#comment-comment",
  );
});

test("generic Inbox prefers the last reachable active workspace and supports non-default membership", () => {
  const archived = {
    workspace_id: "old",
    lifecycle: "archived",
    is_default: true,
  };
  const active = {
    workspace_id: "team",
    lifecycle: "active",
    is_default: false,
  };
  const org = { workspaces: [archived, active] };
  assert.deepEqual(inboxWorkspace([org], archived.workspace_id), {
    org,
    workspace: active,
  });
  const other = {
    workspaces: [{ ...active, workspace_id: "other", is_default: true }],
  };
  assert.deepEqual(inboxWorkspace([org, other], active.workspace_id), {
    org,
    workspace: active,
  });
  assert.deepEqual(inboxWorkspace([org, other]), {
    org: other,
    workspace: other.workspaces[0],
  });
});

test("scope switching looks up recent Workspace within the target Organization only", (t) => {
  const a = {
    workspaces: [
      { workspace_id: "alpha", lifecycle: "active", is_default: true },
    ],
  };
  const b = {
    workspaces: [
      { workspace_id: "bravo", lifecycle: "active", is_default: false },
    ],
  };
  const original = Object.getOwnPropertyDescriptor(
    globalThis,
    "sessionStorage",
  );
  const storage = new Map([[recentWorkspaceKey("alice"), "alpha"]]);
  Object.defineProperty(globalThis, "sessionStorage", {
    configurable: true,
    value: { getItem: (key) => storage.get(key) ?? null },
  });
  t.after(() =>
    original
      ? Object.defineProperty(globalThis, "sessionStorage", original)
      : delete globalThis.sessionStorage,
  );
  assert.equal(readRecentWorkspace("another-account"), null);
  const userRecent = readRecentWorkspace("alice");
  assert.equal(
    inboxWorkspace([a, b], userRecent)?.workspace.workspace_id,
    "alpha",
  );
  assert.equal(
    inboxWorkspace([b], userRecent)?.workspace.workspace_id,
    "bravo",
  );
  assert.equal(
    inboxWorkspace(
      [{ workspaces: [{ ...b.workspaces[0], lifecycle: "archived" }] }],
      userRecent,
    ),
    null,
  );
  const currentLocation = {
    pathname: "/alpha/settings/agent-context",
    search: "?tab=memory",
  };
  const nextLocation = {
    ...currentLocation,
    pathname: "/bravo/settings/agent-context",
  };
  assert.equal(
    blockAgentContextNavigation(
      { currentLocation, nextLocation, historyAction: "PUSH" },
      false,
      true,
    ),
    true,
  );
  assert.equal(readRecentWorkspace("alice"), "alpha");
});

// Direct agent chat creation is governed by server-computed AgentRegistration.dm_eligible.
test("agent DM reuse and readiness use the exact participant pair and server dm_eligible authority", () => {
  const target = {
    id: "dm",
    kind: "dm",
    dm_user_account_id: "alex",
    dm_agent_id: "release",
    can_send: false,
  };
  const summaries = [
    { ...target, id: "channel", kind: "channel" },
    { ...target, id: "someone-else", dm_user_account_id: "casey" },
    { ...target, id: "other-agent", dm_agent_id: "review" },
    { ...target, id: "human-chat", dm_agent_id: null },
    target,
  ];
  assert.equal(existingAgentDm(summaries, "alex", "release"), target);
  assert.equal(existingAgentDm(summaries, "alex", "unknown"), undefined);
  const registration = {
    credential_active: true,
    dm_eligible: true,
    owner_can_write: true,
    delivery_purposes: ["attention"],
    dispatch_eligible: false,
    response_eligible: true,
  };
  for (const presence of ["online", "busy", "offline", "unknown"]) {
    assert.equal(
      agentDmUnavailable({ ...registration, presence }, { readOnly: false }),
      undefined,
    );
  }
  // owner_can_write, delivery_purposes (attention), dispatch_eligible, and response_eligible
  // do NOT override server-computed dm_eligible=true.
  for (const patch of [
    { owner_can_write: false, response_eligible: false },
    {
      delivery_purposes: [],
      dispatch_eligible: true,
      response_eligible: false,
    },
    { dispatch_eligible: false, response_eligible: false },
  ]) {
    assert.equal(
      agentDmUnavailable({ ...registration, ...patch }, { readOnly: false }),
      undefined,
    );
  }
  assert.equal(
    agentDmUnavailable(registration, { readOnly: true }),
    "runtime.messageReadOnly",
  );
  assert.equal(
    agentDmUnavailable(registration, { readOnly: false, unverified: true }),
    "runtime.messageUnverified",
  );
  for (const [patch, expected] of [
    [{ credential_active: false }, "runtime.noActiveCredential"],
    [{ dm_eligible: false }, "runtime.messageDmUnavailable"],
    [{ dm_eligible: undefined }, "runtime.messageDmUnavailable"],
  ]) {
    assert.equal(
      agentDmUnavailable({ ...registration, ...patch }, { readOnly: false }),
      expected,
    );
  }
});
