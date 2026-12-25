import assert from "node:assert/strict";
import { test } from "node:test";
import {
  initialMechanism,
  mechanismReducer,
  savedViewContent,
} from "../src/components/landing-demos.ts";
import {
  initialScenario,
  scenarioAgent,
  scenarioCardColumn,
  scenarioColumns,
  scenarioConversationThreads,
  scenarioInboxBadge,
  scenarioInboxIds,
  scenarioInboxItems,
  scenarioLinkedThread,
  scenarioReducer,
  scenarioRuntime,
} from "../src/components/workspace-demo.ts";

test("autoplay shows pickup, a human decision, and the feedback handoff", () => {
  assert.deepEqual(scenarioColumns(initialScenario).ready, [
    "onboarding",
    "release",
    "polish",
  ]);
  const pickup = scenarioReducer(initialScenario, { type: "tick" });
  assert.ok(scenarioColumns(pickup).active.includes("onboarding"));
  const gate = scenarioReducer(pickup, { type: "tick" });
  assert.deepEqual(scenarioColumns(gate).blocked, ["onboarding"]);
  assert.equal(scenarioInboxBadge(gate).hasGate, true);
  const press = scenarioReducer(gate, { type: "tick" });
  assert.equal(press.pressing, true);
  assert.deepEqual(scenarioColumns(press).blocked, ["onboarding"]);
  assert.equal(scenarioRuntime(gate).builder.status, "waiting");
  assert.equal(scenarioRuntime(gate).scout.status, "running");
  assert.equal(scenarioRuntime(gate).scout.activity, "writing");
  const approved = scenarioReducer(press, { type: "tick" });
  assert.equal(approved.step, 3);
  assert.ok(scenarioColumns(approved).active.includes("onboarding"));
  assert.ok(scenarioColumns(approved).active.includes("feedback"));
  assert.equal(scenarioRuntime(approved).builder.status, "running");
  assert.equal(scenarioRuntime(approved).scout.status, "running");
  const handoff = scenarioReducer(approved, { type: "tick" });
  assert.equal(handoff.step, 3);
  assert.equal(scenarioRuntime(handoff).scout.status, "ready");
  assert.equal(scenarioRuntime(handoff).scout.activity, "handoff");
  assert.ok(scenarioColumns(handoff).done.includes("feedback"));
  assert.ok(scenarioColumns(handoff).ready.includes("release"));
});

test("manual takeover preserves progress and runtime pods follow the work", () => {
  const gate = scenarioReducer(initialScenario, { type: "jump", step: 2 });
  const resumed = scenarioReducer(gate, { type: "resume" });
  const pressed = scenarioReducer(resumed, { type: "tick" });
  const paused = scenarioReducer(pressed, { type: "pause" });
  assert.equal(paused.step, 2);
  assert.equal(paused.pressing, false);
  assert.equal(scenarioReducer(paused, { type: "tick" }), paused);
  const approvedFromPause = scenarioReducer(paused, { type: "approve" });
  assert.ok(scenarioColumns(approvedFromPause).active.includes("onboarding"));
  assert.equal(approvedFromPause.feedbackDone, false);
  const finished = scenarioReducer(approvedFromPause, { type: "finish" });
  assert.equal(finished.feedbackDone, true);
  const assignedAfterFinish = scenarioReducer(finished, { type: "assign" });
  assert.ok(scenarioColumns(assignedAfterFinish).active.includes("polish"));
  assert.deepEqual(scenarioReducer(assignedAfterFinish, { type: "reset" }), {
    ...initialScenario,
    playing: false,
  });

  assert.equal(scenarioAgent(initialScenario, "onboarding"), undefined);
  assert.equal(scenarioRuntime(initialScenario).builder.status, "ready");
  const assigned = scenarioReducer(paused, { type: "assign" });
  assert.deepEqual(scenarioRuntime(assigned).builder, {
    card: "polish",
    activity: "polish",
    status: "running",
  });
  assert.equal(scenarioAgent(assigned, "polish"), "builder");
  const approved = scenarioReducer(assigned, { type: "approve" });
  const selected = scenarioReducer(approved, {
    type: "select",
    card: "feedback",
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
  assert.equal(scenarioRuntime(settled).builder.card, "polish");
});

test("surface switching pauses playback and keeps Inbox triage and card links synchronized", () => {
  const gate = scenarioReducer(initialScenario, { type: "jump", step: 2 });
  const playing = scenarioReducer(gate, { type: "resume" });
  assert.equal(playing.playing, true);
  const inInbox = scenarioReducer(playing, { type: "navigate", view: "inbox" });
  assert.equal(inInbox.view, "inbox");
  assert.equal(inInbox.playing, false);
  assert.equal(scenarioReducer(inInbox, { type: "tick" }), inInbox);
  assert.equal(scenarioInboxIds(inInbox).length, 4);
  assert.equal(scenarioInboxBadge(inInbox).hasGate, true);

  const mentionDone = scenarioReducer(inInbox, {
    type: "toggleInbox",
    id: "channelMention",
  });
  const gateDone = scenarioReducer(mentionDone, {
    type: "toggleInbox",
    id: "gate",
  });
  assert.deepEqual(gateDone.doneInbox, ["channelMention", "gate"]);
  assert.deepEqual(scenarioInboxIds(gateDone), ["dmReply", "update"]);
  assert.equal(scenarioInboxBadge(gateDone).count, 2);
  assert.equal(scenarioCardColumn(gateDone, "onboarding"), "blocked");

  const gateRestored = scenarioReducer(gateDone, {
    type: "toggleInbox",
    id: "gate",
  });
  assert.deepEqual(gateRestored.doneInbox, ["channelMention"]);
  assert.deepEqual(scenarioInboxIds(gateRestored), [
    "gate",
    "dmReply",
    "update",
  ]);
  assert.equal(scenarioInboxBadge(gateRestored).count, 3);
  assert.equal(gateRestored.view, "inbox");

  const approved = scenarioReducer(gateDone, { type: "approve" });
  assert.ok(!scenarioInboxItems(approved).includes("gate"));
  assert.equal(scenarioInboxBadge(approved).count, 2);
  const reopened = scenarioReducer(approved, { type: "jump", step: 2 });
  assert.ok(scenarioInboxIds(reopened).includes("gate"));

  // Approving from Inbox resolves the Blocking Gate while keeping the user in Inbox.
  const approvedInInbox = scenarioReducer(inInbox, { type: "approve" });
  assert.equal(approvedInInbox.view, "inbox");
  assert.equal(approvedInInbox.step, 3);
  assert.equal(scenarioCardColumn(approvedInInbox, "onboarding"), "active");
  assert.equal(scenarioInboxBadge(approvedInInbox).hasGate, false);
  assert.ok(!scenarioInboxItems(approvedInInbox).includes("gate"));

  // Bulk restore clears all Done marks.
  let cleared = approvedInInbox;
  for (const id of scenarioInboxIds(approvedInInbox)) {
    cleared = scenarioReducer(cleared, { type: "toggleInbox", id });
  }
  assert.equal(scenarioInboxIds(cleared).length, 0);
  const restored = scenarioReducer(cleared, { type: "restoreInbox" });
  assert.equal(scenarioInboxIds(restored).length, 3);

  // Visiting #release clears its unread mention badge; clicking #21 jumps to Board.
  assert.equal(restored.channelRead, false);
  const inChannel = scenarioReducer(restored, {
    type: "navigate",
    view: "channel",
  });
  assert.equal(inChannel.channelRead, true);
  assert.equal(inChannel.view, "channel");

  const opened = scenarioReducer(inChannel, {
    type: "openCard",
    card: "onboarding",
  });
  assert.equal(opened.view, "board");
  assert.equal(opened.selected, "onboarding");
  assert.equal(scenarioReducer(opened, { type: "tick" }), opened);

  // Resuming autoplay from DM returns cleanly to the Board.
  const inDm = scenarioReducer(opened, { type: "navigate", view: "dm" });
  assert.equal(inDm.view, "dm");
  const resumed = scenarioReducer(inDm, { type: "resume" });
  assert.equal(resumed.view, "board");
  assert.equal(resumed.playing, true);
});

test("mechanism loops through each scene and manual selection pauses playback", () => {
  let state = initialMechanism;
  for (const next of [1, 2, 3, 0]) {
    state = mechanismReducer(state, { type: "elapsed", step: state.step });
    assert.equal(state.step, next);
  }
  assert.deepEqual(state, initialMechanism);

  const selected = mechanismReducer(state, {
    type: "select",
    step: 2,
  });
  assert.deepEqual(selected, { step: 2, autoplay: false });
  assert.equal(
    mechanismReducer(selected, { type: "elapsed", step: 2 }),
    selected,
  );
  const resumed = mechanismReducer(selected, { type: "toggle" });
  assert.equal(
    mechanismReducer(resumed, { type: "elapsed", step: 0 }),
    resumed,
  );
  assert.equal(mechanismReducer(resumed, { type: "elapsed", step: 2 }).step, 3);
});

test("saved views keep the linked onboarding Card while showing different work", () => {
  assert.deepEqual(savedViewContent("all"), {
    cards: ["onboarding", "polish", "release"],
    showSubcards: false,
    showArchive: true,
  });
  assert.deepEqual(savedViewContent("decisions"), {
    cards: ["onboarding"],
    showSubcards: false,
    showArchive: false,
  });
  assert.deepEqual(savedViewContent("subcards"), {
    cards: ["onboarding"],
    showSubcards: true,
    showArchive: false,
  });
});

test("card inspector linked conversation row shares exact state, quote, and round-trip cardKey with target conversation", () => {
  const assertConsistentLink = (state) => {
    const linked = scenarioLinkedThread(state);
    assert.ok(linked, `expected linked thread for ${state.selected}`);
    assert.equal(linked.card, state.selected);
    const targetThreads = scenarioConversationThreads(state, linked.view);
    const matching = targetThreads.find(
      (thread) => thread.card === linked.card,
    );
    assert.ok(matching, `expected thread in ${linked.view} for ${linked.card}`);
    assert.ok(
      matching.messages.some(
        (msg) => msg.speaker === linked.speaker && msg.quote === linked.quote,
      ),
    );
  };

  assert.equal(scenarioInboxBadge(initialScenario).count, 3);
  assert.deepEqual(scenarioLinkedThread(initialScenario), {
    view: "channel",
    card: "onboarding",
    speaker: "maya",
    quote: "channelInviteProposal",
  });
  assertConsistentLink(initialScenario);

  // Completed brand card (#12) has no conversation and never borrows #21.
  const brand = scenarioReducer(initialScenario, {
    type: "select",
    card: "brand",
  });
  assert.equal(scenarioLinkedThread(brand), null);

  // Unfinished feedback (#15) has no premature "ready" thread; unfinished release (#24) shows working summary and round-trips back to #24.
  const feedbackBefore = scenarioReducer(initialScenario, {
    type: "select",
    card: "feedback",
  });
  assert.equal(scenarioLinkedThread(feedbackBefore), null);

  const releaseBefore = scenarioReducer(initialScenario, {
    type: "select",
    card: "release",
  });
  assert.deepEqual(scenarioLinkedThread(releaseBefore), {
    view: "channel",
    card: "release",
    speaker: "space",
    quote: "channelReleaseWorking",
  });
  assertConsistentLink(releaseBefore);
  const inChannelFromRelease = scenarioReducer(releaseBefore, {
    type: "navigate",
    view: "channel",
  });
  assert.ok(
    !scenarioConversationThreads(inChannelFromRelease, "channel").some((t) =>
      t.messages.some((m) => m.quote === "channelReleaseReady"),
    ),
  );
  const backToRelease = scenarioReducer(inChannelFromRelease, {
    type: "select",
    card: "release",
  });
  assert.equal(backToRelease.view, "board");
  assert.equal(backToRelease.selected, "release");

  const beat1 = scenarioReducer(initialScenario, { type: "tick" });
  assert.deepEqual(scenarioLinkedThread(beat1), {
    view: "channel",
    card: "onboarding",
    speaker: "space",
    quote: "channelInviteLinked",
  });
  assertConsistentLink(beat1);

  const beat2 = scenarioReducer(beat1, { type: "tick" });
  assert.equal(scenarioInboxBadge(beat2).count, 4);
  assert.deepEqual(scenarioLinkedThread(beat2), {
    view: "channel",
    card: "onboarding",
    speaker: "space",
    quote: "channelInviteLinked",
  });

  const approved = scenarioReducer(beat2, { type: "approve" });
  assert.equal(scenarioInboxBadge(approved).count, 3);
  assert.deepEqual(scenarioLinkedThread(approved), {
    view: "channel",
    card: "onboarding",
    speaker: "maya",
    quote: "channelInviteApproved",
  });
  assertConsistentLink(approved);

  // Once feedback finishes, #15 and #24 each expose their own #release thread and card backlink.
  const finished = scenarioReducer(approved, { type: "finish" });
  const feedbackAfter = scenarioReducer(finished, {
    type: "select",
    card: "feedback",
  });
  assert.deepEqual(scenarioLinkedThread(feedbackAfter), {
    view: "channel",
    card: "feedback",
    speaker: "space",
    quote: "channelFeedbackPinned",
  });
  assertConsistentLink(feedbackAfter);

  const releaseAfter = scenarioReducer(finished, {
    type: "select",
    card: "release",
  });
  assert.deepEqual(scenarioLinkedThread(releaseAfter), {
    view: "channel",
    card: "release",
    speaker: "space",
    quote: "channelReleaseReady",
  });
  assertConsistentLink(releaseAfter);

  // Non-#21 DM round-trip: #19 (polish) has no DM before assignment; once assigned, jumping to @Space DM exposes #19's message and returns to #19.
  const polishUnassigned = scenarioReducer(approved, {
    type: "select",
    card: "polish",
  });
  assert.equal(scenarioLinkedThread(polishUnassigned), null);

  const polishAssigned = scenarioReducer(polishUnassigned, { type: "assign" });
  const polishLink = scenarioLinkedThread(polishAssigned);
  assert.deepEqual(polishLink, {
    view: "dm",
    card: "polish",
    speaker: "space",
    quote: "dmPolishAssigned",
  });
  assertConsistentLink(polishAssigned);
  const inDmFromPolish = scenarioReducer(polishAssigned, {
    type: "navigate",
    view: polishLink.view,
  });
  const dmPolishThread = scenarioConversationThreads(inDmFromPolish, "dm").find(
    (thread) => thread.card === "polish",
  );
  assert.ok(dmPolishThread);
  const backToPolish = scenarioReducer(inDmFromPolish, {
    type: "select",
    card: dmPolishThread.card,
  });
  assert.equal(backToPolish.view, "board");
  assert.equal(backToPolish.selected, "polish");
});
