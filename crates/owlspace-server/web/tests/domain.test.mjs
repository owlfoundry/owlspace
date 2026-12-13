import assert from "node:assert/strict";
import { URLSearchParams } from "node:url";
import { test } from "node:test";
import { createQuerySerializer } from "openapi-fetch";
import {
  cardListQuerySerializer,
  pickedValues,
  resolveCardView,
} from "../src/api/card-views.ts";
import { formatBytes } from "../src/api/format.ts";
import {
  isAccessLossStatus,
  noticeIds,
  visibleNotices,
} from "../src/api/inbox-selection.ts";
import { guardMode, guardOverride } from "../src/api/loop-guard.ts";
import { reviewedRevision } from "../src/api/revision-draft.ts";
import {
  scheduleTiming,
  timingPresets,
} from "../src/pages/automation/timing.ts";

test("Card array filters serialize as one CSV value per field", () => {
  const fields = {
    categories: ["ready", "review"],
    priorities: ["high", "urgent"],
    assignee_ids: ["a", "b"],
    milestone_ids: ["m1", "m2"],
    label_ids: ["t1", "t2"],
  };
  const query = new URLSearchParams(
    createQuerySerializer(cardListQuerySerializer)(fields),
  );
  for (const [key, values] of Object.entries(fields))
    assert.deepEqual(query.getAll(key), [values.join(",")]);
  assert.deepEqual(
    pickedValues("high,retired,high,urgent", ["none", "high", "urgent"]),
    ["high", "urgent"],
  );
  assert.deepEqual(pickedValues("high", ["high", "urgent"]), ["high"]);
});

test("saved views cannot cross anchors and defaults use the effective definition", () => {
  const definition = { filters: { priorities: ["high"] } };
  const views = [
    { id: "board-view", board_id: "board-1", definition },
    { id: "workspace-view", definition },
  ];
  assert.equal(
    resolveCardView("board-view", null, views, undefined).requestedView,
    undefined,
  );
  assert.equal(
    resolveCardView("board-view", "board-1", views, undefined).definition,
    definition,
  );
  assert.equal(
    resolveCardView("workspace-view", null, views, undefined).requestedView,
    "workspace-view",
  );
  assert.equal(
    resolveCardView("unknown", "board-1", views, undefined).selected,
    "all",
  );
  assert.equal(
    resolveCardView("all", "board-1", views, definition).definition,
    undefined,
  );
  assert.equal(
    resolveCardView("default", "board-1", views, definition).definition,
    definition,
  );
});

test("revision conflict keeps the write fence until explicitly accepting a newer revision", () => {
  assert.deepEqual(reviewedRevision(7, undefined, 9), {
    revision: 7,
    conflicted: false,
  });
  assert.deepEqual(reviewedRevision(7, 7, 9), {
    revision: 7,
    conflicted: true,
  });
  assert.deepEqual(reviewedRevision(7, 7, 6, true), {
    revision: 7,
    conflicted: true,
  });
  assert.deepEqual(reviewedRevision(7, 7, 9, true), {
    revision: 9,
    conflicted: false,
  });
});

test("Loop Guard mapping keeps inheritance, disabling, and custom limits distinct", () => {
  assert.equal(guardMode(undefined), "inherit");
  for (const value of [null, 0, 15, 2147483647])
    assert.equal(guardOverride(guardMode(value), value ?? 0), value);
});

test("schedule presets and one-time input produce the existing API timing variants", () => {
  assert.deepEqual(
    timingPresets.map(({ mode, value }) => scheduleTiming(mode, value)),
    [
      { kind: "interval", interval_seconds: 900 },
      { kind: "interval", interval_seconds: 3600 },
      { kind: "cron", cron_expr: "0 9 * * *" },
      { kind: "cron", cron_expr: "0 9 * * 1-5" },
    ],
  );
  assert.deepEqual(scheduleTiming("once", "2030-06-15T09:00"), {
    kind: "once",
    once_at: "2030-06-15T09:00:00.000Z",
  });
});

test("attachment sizes use binary units", () => {
  for (const [bytes, label] of [
    [0, "0 B"],
    [30, "30 B"],
    [1536, "1.5 KiB"],
    [1024 ** 3, "1 GiB"],
  ])
    assert.equal(formatBytes(bytes), label);
});

test("Inbox only mutates registered rows for currently visible groups", () => {
  const registered = new Map([
    ["one", [{ id: "shown" }, { id: "duplicate" }]],
    ["two", [{ id: "duplicate" }]],
    ["old-tab", [{ id: "old" }]],
  ]);
  assert.deepEqual(
    noticeIds(visibleNotices(["one", "two", "not-yet-seen"], registered)),
    ["shown", "duplicate"],
  );
  assert.deepEqual(noticeIds(visibleNotices([], registered)), []);
  for (const status of [403, 404])
    assert.equal(isAccessLossStatus(status), true);
  for (const status of [401, 409, 429, 500])
    assert.equal(isAccessLossStatus(status), false);
});
