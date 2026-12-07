import assert from "node:assert/strict";
import { test } from "node:test";
import {
  initialScenario,
  scenarioColumns,
  scenarioReducer,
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
  const handoff = scenarioReducer(press, { type: "tick" });
  assert.equal(handoff.step, 3);
  assert.ok(scenarioColumns(handoff).active.includes("campaign"));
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
