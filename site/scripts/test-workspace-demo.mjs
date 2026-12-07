import assert from "node:assert/strict";
import { test } from "node:test";
import {
  initialScenario,
  scenarioAgent,
  scenarioColumns,
  scenarioReducer,
  scenarioRuntime,
} from "../src/components/workspace-demo.ts";

test("autoplay shows pickup, a human decision, and the research handoff", () => {
  assert.deepEqual(scenarioColumns(initialScenario).ready, [
    "campaign",
    "report",
    "outreach",
  ]);
  const pickup = scenarioReducer(initialScenario, { type: "tick" });
  assert.ok(scenarioColumns(pickup).active.includes("campaign"));
  const gate = scenarioReducer(pickup, { type: "tick" });
  assert.deepEqual(scenarioColumns(gate).blocked, ["campaign"]);
  const press = scenarioReducer(gate, { type: "tick" });
  assert.equal(press.pressing, true);
  assert.deepEqual(scenarioColumns(press).blocked, ["campaign"]);
  assert.equal(scenarioRuntime(gate).scribe.status, "waiting");
  assert.equal(scenarioRuntime(gate).scout.status, "running");
  assert.equal(scenarioRuntime(gate).scout.activity, "writing");
  const approved = scenarioReducer(press, { type: "tick" });
  assert.equal(approved.step, 3);
  assert.ok(scenarioColumns(approved).active.includes("campaign"));
  assert.ok(scenarioColumns(approved).active.includes("research"));
  assert.equal(scenarioRuntime(approved).scribe.status, "running");
  assert.equal(scenarioRuntime(approved).scout.status, "running");
  const handoff = scenarioReducer(approved, { type: "tick" });
  assert.equal(handoff.step, 3);
  assert.equal(scenarioRuntime(handoff).scout.status, "ready");
  assert.equal(scenarioRuntime(handoff).scout.activity, "handoff");
  assert.ok(scenarioColumns(handoff).done.includes("research"));
  assert.ok(scenarioColumns(handoff).ready.includes("report"));
});

test("manual takeover preserves progress and permits independent actions", () => {
  const gate = scenarioReducer(initialScenario, { type: "jump", step: 2 });
  const resumed = scenarioReducer(gate, { type: "resume" });
  const pressed = scenarioReducer(resumed, { type: "tick" });
  const paused = scenarioReducer(pressed, { type: "pause" });
  assert.equal(paused.step, 2);
  assert.equal(paused.pressing, false);
  assert.equal(scenarioReducer(paused, { type: "tick" }), paused);
  const approved = scenarioReducer(paused, { type: "approve" });
  assert.ok(scenarioColumns(approved).active.includes("campaign"));
  assert.equal(approved.researchDone, false);
  const finished = scenarioReducer(approved, { type: "finish" });
  assert.equal(finished.researchDone, true);
  const assigned = scenarioReducer(finished, { type: "assign" });
  assert.ok(scenarioColumns(assigned).active.includes("outreach"));
  assert.deepEqual(scenarioReducer(assigned, { type: "reset" }), {
    ...initialScenario,
    playing: false,
  });
});

test("runtime pods follow manual work, not the autoplay beat", () => {
  assert.equal(scenarioAgent(initialScenario, "campaign"), undefined);
  assert.equal(scenarioRuntime(initialScenario).scribe.status, "ready");
  const blocked = scenarioReducer(initialScenario, { type: "jump", step: 2 });
  const assigned = scenarioReducer(blocked, { type: "assign" });
  assert.deepEqual(scenarioRuntime(assigned).scribe, {
    card: "outreach",
    activity: "outreach",
    status: "running",
  });
  assert.equal(scenarioAgent(assigned, "outreach"), "scribe");
  const approved = scenarioReducer(assigned, { type: "approve" });
  const selected = scenarioReducer(approved, {
    type: "select",
    card: "research",
  });
  assert.equal(scenarioAgent(selected, selected.selected), "scout");
  assert.equal(scenarioReducer(selected, { type: "tick" }), selected);
  assert.equal(scenarioRuntime(selected).scout.status, "running");
  assert.equal(
    scenarioRuntime(scenarioReducer(selected, { type: "finish" })).scout.status,
    "ready",
  );
  const settled = scenarioReducer(assigned, { type: "jump", step: 3 });
  assert.equal(scenarioRuntime(settled).scout.status, "ready");
  assert.equal(scenarioRuntime(settled).scribe.card, "outreach");
});
