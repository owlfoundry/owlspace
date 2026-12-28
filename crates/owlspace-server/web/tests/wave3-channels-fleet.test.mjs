import assert from "node:assert/strict";
import { test } from "node:test";
import { tagGroups } from "../src/api/channel-tags.ts";
import {
  changeRuntimeHarness,
  replaceRuntime,
  runtimeDraft,
  runtimeEdits,
  runtimeValues,
} from "../src/api/runtime-config-draft.ts";
import { en } from "../src/i18n/en.ts";
import { zh } from "../src/i18n/zh.ts";

test("channel tags group only caller-visible ordinary channels, dedupe per group and preserve spelling", () => {
  const visible = [
    {
      id: "general",
      kind: "public",
      tags: ["Straße", "Release"],
      tag_keys: ["strasse", "release"],
    },
    {
      id: "design",
      kind: "private",
      tags: ["STRASSE", "Design", "Design"],
      tag_keys: ["strasse", "design", "design"],
    },
    { id: "empty", kind: "public", tags: [] },
    {
      id: "direct",
      kind: "dm",
      tags: ["Private draft"],
      tag_keys: ["private draft"],
    },
    { id: "human", kind: "human_dm", tags: ["Another draft"] },
  ];
  const groups = tagGroups(visible);
  assert.deepEqual(
    groups.map(({ tag, channels }) => [tag.name, channels.map(({ id }) => id)]),
    [
      ["Straße", ["general", "design"]],
      ["Release", ["general"]],
      ["Design", ["design"]],
    ],
  );
});

test("runtime PUT preserves collapsed settings and concurrent untouched values, but clears an incompatible channel", () => {
  const saved = runtimeDraft({
    harness: "claude",
    channel: "headless-stream",
    model: "old",
    reasoning_effort: "high",
    max_concurrent_turns: 4,
  });
  const edit = runtimeEdits(saved, { ...saved, model: "new" });
  assert.deepEqual(edit, { model: "new" });
  assert.deepEqual(
    runtimeEdits(saved, { ...saved, ...edit, model: "old" }),
    {},
  );
  const replaced = replaceRuntime({
    ...saved,
    max_concurrent_turns: "8",
    ...edit,
  });
  assert.deepEqual(replaced, {
    harness: "claude",
    channel: "headless-stream",
    model: "new",
    reasoning_effort: "high",
    max_concurrent_turns: 8,
  });
  assert.equal(
    replaceRuntime(
      changeRuntimeHarness({ ...saved, ...edit }, "codex", ["acp"]),
    ).channel,
    null,
  );
  assert.equal(
    replaceRuntime(
      changeRuntimeHarness({ ...saved, ...edit }, "claude", [
        "headless-stream",
      ]),
    ).model,
    "new",
  );
});

test("an organization admin can save a model without changing a machine owner's runtime lane", () => {
  const saved = runtimeDraft({
    harness: "claude",
    channel: "headless-stream",
    model: "old",
  });
  const draft = { harness: "", channel: "", model: "new" };
  assert.deepEqual(replaceRuntime(runtimeValues(saved, draft, false)), {
    harness: "claude",
    channel: "headless-stream",
    model: "new",
    reasoning_effort: null,
    max_concurrent_turns: null,
  });
});

test("bilingual destructive actions and failure stages keep distinct meanings", () => {
  for (const [dictionary, values] of [
    [en, ["Delete", "Confirm delete", "Delete machine"]],
    [zh, ["删除", "确认删除", "删除机器"]],
  ]) {
    assert.deepEqual(
      [
        dictionary["boardSettings.retire"],
        dictionary["boardSettings.confirmRetirement"],
        dictionary["fleet.retireMachineTitle"],
      ],
      values,
    );
    assert.equal(
      new Set([
        dictionary["display.claim_deadline_expired"],
        dictionary["display.delivery_deadline_expired"],
        dictionary["display.execution_lease_expired"],
      ]).size,
      3,
    );
    assert.equal(
      new Set([
        dictionary["fleet.revoke"],
        dictionary["fleet.detach"],
        dictionary["fleet.retireMachine"],
      ]).size,
      3,
    );
    assert.ok(
      Object.entries(dictionary)
        .filter(([key]) => key.startsWith("runtime.agentConnected"))
        .every(
          ([, value]) =>
            !/^(?:Credential (?:activated|is active)|凭据已激活)/.test(value),
        ),
    );
  }
  assert.match(en["runtimeAccounts.deviceInstructions"], /device/);
  assert.match(en["install.device"], /device/);
});
