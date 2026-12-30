import { orgKey } from "../src/api/query-keys.ts";
import assert from "node:assert/strict";
import { test } from "node:test";
import {
  InfiniteQueryObserver,
  onlineManager,
  QueryClient,
  QueryObserver,
} from "@tanstack/react-query";
import { contextQueryKey } from "../src/api/agent-context-model.ts";
import {
  coalesceRecovery,
  queueVisibilityRefresh,
  reconnectDelay,
  refreshWorkspaceQueries,
  workspaceEventQuery,
  workspaceVisibilityRefresh,
} from "../src/api/realtime-policy.ts";
import {
  chatFilesAccess,
  chatFilesKey,
  visibleChatFiles,
  workspaceKey,
} from "../src/api/workspace-cache.ts";

const scope = { org: "design", workspace: "studio" };
const other = { ...scope, workspace: "lab" };
const context = (where, layer) =>
  contextQueryKey({ ...where, layer, account: "alex" }, "instructions");

test("auth refresh reaches workspace, organization and personal Agent Context, never another scope", async () => {
  const client = new QueryClient();
  const affected = [
    context(scope, "workspace"),
    context(scope, "organization"),
    context(scope, "personal"),
    workspaceKey(scope, "cards", "all"),
  ];
  const unaffected = [
    context(other, "workspace"),
    context({ ...scope, org: "marketing" }, "organization"),
  ];
  for (const key of [...affected, ...unaffected])
    client.setQueryData(key, [key]);
  await refreshWorkspaceQueries(client, scope, "workspace");
  for (const key of affected)
    assert.equal(client.getQueryState(key).isInvalidated, true);
  for (const key of unaffected)
    assert.equal(client.getQueryState(key).isInvalidated, false);
  assert.equal(
    workspaceEventQuery(context(scope, "workspace"), scope, "agent-context"),
    true,
  );
  assert.equal(
    workspaceEventQuery(context(scope, "workspace"), scope, "board:ticket"),
    false,
  );
  assert.equal(
    workspaceEventQuery(
      workspaceKey(scope, "board", "columns", { boardId: "ticket" }),
      scope,
      "board:ticket",
    ),
    true,
  );
  assert.equal(
    workspaceEventQuery(
      workspaceKey(scope, "board", "columns", { boardId: "other" }),
      scope,
      "board:ticket",
    ),
    false,
  );
  client.clear();
});

test("visibility hints remove inactive Chat Files and clear active private metadata before a fresh read", async () => {
  for (const topic of ["channels", "workspace"]) {
    const client = new QueryClient();
    const key = chatFilesKey(scope);
    const sibling = chatFilesKey(other);
    const channel = workspaceKey(scope, "channels", "history", {
      ownerId: "private-room",
      generation: 0,
      mode: "tail",
    });
    const privateItems = ["private.pdf"];
    const access = chatFilesAccess(client, scope);
    const privateData = { pages: [{ generation: 0, items: privateItems }] };
    client.setQueryData(key, privateData);
    client.setQueryData(sibling, privateItems);
    client.setQueryData(channel, privateItems);
    const deferred = Promise.withResolvers();
    const started = Promise.withResolvers();
    const observer = new QueryObserver(client, {
      queryKey: key,
      staleTime: Infinity,
      queryFn: async () => {
        const generation = access.snapshot();
        started.resolve();
        return { pages: [{ generation, items: await deferred.promise }] };
      },
    });
    const stop = observer.subscribe(() => {});
    const visible = () =>
      visibleChatFiles(observer.getCurrentResult(), access.snapshot());
    assert.deepEqual(visible(), privateData);
    const refresh = refreshWorkspaceQueries(client, scope, topic);
    assert.equal(visible(), undefined);
    assert.equal(client.getQueryData(channel), undefined);
    assert.equal(client.getQueryData(sibling), privateItems);
    await started.promise;
    deferred.resolve(["public.pdf"]);
    await refresh;
    assert.deepEqual(visible()?.pages[0].items, ["public.pdf"]);
    stop();
    await refreshWorkspaceQueries(client, scope, topic);
    assert.equal(client.getQueryData(key), undefined);
    client.clear();
  }
});

test("visibility recovery replaces an initial channel tail GET already in flight", async () => {
  const client = new QueryClient();
  const stale = Promise.withResolvers();
  const attempts = [];
  const history = new InfiniteQueryObserver(client, {
    queryKey: workspaceKey(scope, "channels", "history", {
      ownerId: "general",
      generation: 0,
      mode: "tail",
    }),
    initialPageParam: null,
    getNextPageParam: () => undefined,
    queryFn: ({ signal }) => {
      attempts.push(signal);
      return attempts.length === 1 ? stale.promise : Promise.resolve("fresh");
    },
  });
  const sibling = new InfiniteQueryObserver(client, {
    queryKey: workspaceKey(other, "channels", "history", {
      ownerId: "general",
      generation: 0,
      mode: "tail",
    }),
    initialPageParam: null,
    getNextPageParam: () => undefined,
    queryFn: () => stale.promise,
  });
  const stop = history.subscribe(() => {});
  const stopSibling = sibling.subscribe(() => {});
  try {
    assert.equal(attempts.length, 1);
    const visibility = workspaceVisibilityRefresh(client, scope, () => true);
    await visibility.domains("organization");
    assert.equal(attempts.length, 2);
    assert.equal(attempts[0].aborted, true);
    const siblingRead = sibling.refetch();
    stale.resolve("stale");
    assert.deepEqual((await siblingRead).data.pages, ["stale"]);
    assert.deepEqual(history.getCurrentResult().data.pages, ["fresh"]);
  } finally {
    stop();
    stopSibling();
    client.clear();
  }
});

test("socket recovery deduplicates focus/online/open and keeps one trailing authority refresh", async () => {
  let now = 100;
  const releases = [];
  const recover = coalesceRecovery(
    (urgent) => {
      const { promise, resolve } = Promise.withResolvers();
      releases.push({ urgent, resolve });
      return promise;
    },
    () => now,
  );
  const first = recover();
  assert.equal(recover(), first);
  assert.equal(recover(), first);
  await Promise.resolve();
  assert.equal(releases.length, 1);
  assert.equal(recover(true), first);
  assert.equal(recover(true), first);
  releases[0].resolve();
  await Promise.resolve();
  assert.equal(releases.length, 2);
  assert.equal(releases[1].urgent, true);
  releases[1].resolve();
  await first;
  await recover();
  assert.equal(releases.length, 2);
  now += 751;
  const next = recover();
  await Promise.resolve();
  assert.equal(releases.length, 3);
  releases[2].resolve();
  await next;
});

test("reconnect has bounded jitter before and at the backoff cap", () => {
  assert.equal(
    reconnectDelay(0, () => 0),
    250,
  );
  assert.equal(
    reconnectDelay(0, () => 1),
    500,
  );
  assert.equal(
    reconnectDelay(3, () => 0.5),
    3000,
  );
  assert.equal(
    reconnectDelay(100, () => 0),
    15000,
  );
  assert.equal(
    reconnectDelay(100, () => 1),
    30000,
  );
});

test("Chat Files remount starts blank even if a previously authorized view survives and the fresh read fails", async () => {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  const closed = chatFilesKey(scope, "closed-view");
  const remount = chatFilesKey(scope, "new-view");
  client.setQueryData(closed, {
    pages: [{ items: ["private.pdf"] }],
    pageParams: [""],
  });
  const fresh = new InfiniteQueryObserver(client, {
    queryKey: remount,
    initialPageParam: "",
    queryFn: async () => {
      throw Error("offline");
    },
    getNextPageParam: () => undefined,
  });
  const unsubscribe = fresh.subscribe(() => {});
  assert.equal(fresh.getCurrentResult().data, undefined);
  const error = await fresh.refetch();
  assert.equal(error.isError, true);
  assert.equal(error.data, undefined);
  unsubscribe();
  client.clear();
});

test("channel visibility hints do not restart a running read; a trailing workspace update supersedes repeated channel hints", async () => {
  const started = [];
  const run = queueVisibilityRefresh((topic) => {
    const ready = Promise.withResolvers();
    started.push({ topic, ...ready });
    return ready.promise;
  });
  const first = run("channels");
  await Promise.resolve();
  assert.equal(started.length, 1);
  assert.equal(run("channels"), first);
  assert.equal(run("workspace"), first);
  assert.equal(run("channels"), first);
  assert.equal(started.length, 1);
  started[0].resolve();
  await Promise.resolve();
  assert.deepEqual(
    started.map((x) => x.topic),
    ["channels", "workspace"],
  );
  started[1].resolve();
  await first;
});

test("channel hints hide Chat Files immediately and reread past an in-flight roster and obsolete attachment response", async (t) => {
  const client = new QueryClient();
  const access = chatFilesAccess(client, scope);
  const visibility = workspaceVisibilityRefresh(client, scope, () => true);
  const deferredRoster = Promise.withResolvers();
  const rosterStarted = Promise.withResolvers();
  const reads = Array.from({ length: 3 }, () => ({
    started: Promise.withResolvers(),
    done: Promise.withResolvers(),
  }));
  const filesKey = chatFilesKey(scope, "view");
  const rosterKey = workspaceKey(scope, "roster", "mention-candidates");
  client.setQueryData(rosterKey, ["cached member"]);
  client.setQueryData(filesKey, {
    pages: [{ generation: 0, items: ["private.pdf"] }],
    pageParams: [""],
  });
  const roster = new QueryObserver(client, {
    queryKey: rosterKey,
    staleTime: Infinity,
    queryFn: () => {
      rosterStarted.resolve();
      return deferredRoster.promise;
    },
  });
  let readsStarted = 0;
  const files = new InfiniteQueryObserver(client, {
    queryKey: filesKey,
    staleTime: Infinity,
    initialPageParam: "",
    getNextPageParam: () => undefined,
    queryFn: async () => {
      const generation = access.snapshot();
      const read = reads[readsStarted++];
      read.started.resolve(generation);
      return { generation, items: await read.done.promise };
    },
  });
  const snapshots = [];
  const getVisible = () =>
    visibleChatFiles(files.getCurrentResult(), access.snapshot())?.pages[0]
      .items;
  const firstVisible = Promise.withResolvers();
  const stopRoster = roster.subscribe(() => {});
  const stopFiles = files.subscribe(() => {
    const visible = getVisible();
    snapshots.push(visible);
    if (visible) firstVisible.resolve(visible);
  });
  t.after(() => {
    stopFiles();
    stopRoster();
    client.clear();
  });

  const first = visibility.channels();
  assert.equal(getVisible(), undefined);
  await rosterStarted.promise;
  assert.equal(await reads[0].started.promise, 1);
  reads[0].done.resolve(["private.pdf"]);
  assert.deepEqual(await firstVisible.promise, ["private.pdf"]);
  assert.equal(roster.getCurrentResult().isFetching, true);

  const subsequent = snapshots.length;
  const second = visibility.channels();
  assert.equal(access.snapshot(), 2);
  assert.equal(files.getCurrentResult().isFetching, false);
  assert.equal(getVisible(), undefined); // Gate precedes the attachment refetch.
  assert.equal(await reads[1].started.promise, 2); // The roster is still waiting.
  assert.equal(roster.getCurrentResult().isFetching, true);

  const third = visibility.channels();
  assert.equal(access.snapshot(), 3);
  assert.equal(getVisible(), undefined);
  assert.equal(readsStarted, 2); // Don't abort the in-flight attachment read.
  reads[1].done.resolve(["obsolete.pdf"]);
  assert.equal(await reads[2].started.promise, 3);
  assert.deepEqual(files.getCurrentResult().data.pages[0].items, [
    "obsolete.pdf",
  ]);
  assert.equal(getVisible(), undefined);
  assert.ok(
    snapshots.slice(subsequent).every((snapshot) => snapshot === undefined),
  );
  assert.equal(roster.getCurrentResult().isFetching, true);

  reads[2].done.resolve(["public.pdf"]);
  deferredRoster.resolve(["current member"]);
  await Promise.all([first, second, third]);
  assert.deepEqual(getVisible(), ["public.pdf"]);
});

test("a paused pagination request cannot satisfy Chat Files reauthorization on reconnect", async (t) => {
  const client = new QueryClient();
  client.mount();
  const access = chatFilesAccess(client, scope);
  const queryKey = chatFilesKey(scope, "paused-page");
  client.setQueryData(queryKey, {
    pages: [{ generation: 0, items: ["private.pdf"], next: "next" }],
    pageParams: [""],
  });
  const cursors = [];
  const observer = new InfiniteQueryObserver(client, {
    queryKey,
    initialPageParam: "",
    staleTime: Infinity,
    getNextPageParam: (page) => page.next,
    queryFn: async ({ pageParam }) => {
      const generation = access.snapshot();
      cursors.push(pageParam);
      return { generation, items: pageParam ? [] : ["current.pdf"] };
    },
  });
  const stop = observer.subscribe(() => {});
  t.after(() => {
    stop();
    client.unmount();
    client.clear();
    onlineManager.setOnline(true);
  });
  onlineManager.setOnline(false);
  const next = observer.fetchNextPage({ cancelRefetch: false });
  assert.equal(observer.getCurrentResult().fetchStatus, "paused");
  const refresh = access.refresh();
  await Promise.resolve();
  assert.deepEqual(cursors, []);
  assert.equal(
    visibleChatFiles(observer.getCurrentResult(), access.snapshot()),
    undefined,
  );
  onlineManager.setOnline(true);
  await next;
  await refresh;
  assert.deepEqual(cursors, ["next", ""]);
  assert.deepEqual(
    visibleChatFiles(observer.getCurrentResult(), access.snapshot())?.pages[0]
      .items,
    ["current.pdf"],
  );
});

test("Workspace hints leave Organization file caches alone; Organization hints include them", async () => {
  const keys = [
    orgKey(scope.org, "space-files", "space", { drive: "personal" }),
    orgKey(scope.org, "personal-file-usage", "usage"),
    orgKey(scope.org, "organization-usage", "usage"),
  ];
  const workspaceFiles = workspaceKey(scope, "files", "space");
  const siblingFiles = workspaceKey(other, "files", "space");
  const client = new QueryClient();
  for (const key of [...keys, workspaceFiles, siblingFiles])
    client.setQueryData(key, []);
  await refreshWorkspaceQueries(client, scope, "workspace");
  assert.equal(client.getQueryState(workspaceFiles).isInvalidated, true);
  for (const key of [...keys, siblingFiles])
    assert.equal(client.getQueryState(key).isInvalidated, false);
  await refreshWorkspaceQueries(client, scope, "organization");
  for (const key of keys)
    assert.equal(client.getQueryState(key).isInvalidated, true);
  assert.equal(client.getQueryState(siblingFiles).isInvalidated, false);
  client.clear();
});
