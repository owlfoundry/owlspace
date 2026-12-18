import assert from "node:assert/strict";
import { test } from "node:test";
import {
  agentsRedirect,
  resolveSettings,
  resolveWorkspace,
  workspaceReturn,
} from "../src/routes.ts";
import {
  applyPromptCopyResult,
  deriveAgentOnboardingState,
  deriveMachineOnboardingState,
  initialPromptCopyState,
  resetCopiedFeedback,
  startVisibilityPolling,
  togglePromptPreview,
} from "../src/pages/fleet/onboarding-state.ts";

test("AddMachine auto-preselects a unique new machine, skips warning on target action, and keeps conservative close warning", () => {
  const existing = {
    id: "m-old-1",
    name: "Old Desktop",
    attached: true,
    reported: true,
  };
  const known = new Set([existing.id]);

  const waiting = deriveMachineOnboardingState({
    tokenIssued: true,
    machines: [existing],
    machinesReady: true,
    known,
    selection: "",
    refreshed: false,
  });
  assert.equal(waiting.phase, "waiting");
  assert.equal(waiting.selected, undefined);
  assert.equal(waiting.showPicker, false);
  assert.equal(waiting.shouldPoll, true);
  assert.equal(waiting.shouldWarnOnProceed, true);
  assert.equal(waiting.shouldWarnOnClose, true);

  const enrolled = {
    id: "m-new-1",
    name: "Studio MacBook",
    attached: true,
    reported: false,
  };
  const enrolledState = deriveMachineOnboardingState({
    tokenIssued: true,
    machines: [existing, enrolled],
    machinesReady: true,
    known,
    selection: "",
    refreshed: false,
  });
  assert.equal(enrolledState.phase, "enrolled");
  assert.equal(enrolledState.selected?.id, "m-new-1");
  assert.equal(enrolledState.showPicker, false);
  assert.equal(enrolledState.shouldPoll, true);
  assert.equal(enrolledState.shouldWarnOnProceed, false);
  assert.equal(enrolledState.shouldWarnOnClose, true);

  const reportedState = deriveMachineOnboardingState({
    tokenIssued: true,
    machines: [existing, { ...enrolled, reported: true, harnesses: ["codex"] }],
    machinesReady: true,
    known,
    selection: "",
    refreshed: false,
  });
  assert.equal(reportedState.phase, "reported");
  assert.equal(reportedState.selected?.id, "m-new-1");
  assert.equal(reportedState.showPicker, false);
  assert.equal(reportedState.shouldPoll, false);
  assert.equal(reportedState.shouldWarnOnProceed, false);
  assert.equal(reportedState.shouldWarnOnClose, true);
});

test("AddMachine leaves multiple new machines unselected and keeps polling and warnings until the user chooses one", () => {
  const known = new Set(["m-old-1"]);
  const machines = [
    { id: "m-old-1", name: "Old", attached: true, reported: true },
    { id: "m-new-1", name: "Host A", attached: true, reported: true },
    { id: "m-new-2", name: "Host B", attached: false, reported: false },
  ];

  const ambiguous = deriveMachineOnboardingState({
    tokenIssued: true,
    machines,
    machinesReady: true,
    known,
    selection: "",
    refreshed: false,
  });
  assert.equal(ambiguous.phase, "ambiguous");
  assert.equal(ambiguous.selected, undefined);
  assert.equal(ambiguous.showPicker, true);
  assert.equal(ambiguous.shouldPoll, true);
  assert.equal(ambiguous.shouldWarnOnProceed, true);
  assert.equal(ambiguous.shouldWarnOnClose, true);

  const chosenUnreported = deriveMachineOnboardingState({
    tokenIssued: true,
    machines,
    machinesReady: true,
    known,
    selection: "m-new-2",
    refreshed: false,
  });
  assert.equal(chosenUnreported.selected?.id, "m-new-2");
  assert.equal(chosenUnreported.phase, "enrolled");
  assert.equal(chosenUnreported.showPicker, true);
  assert.equal(chosenUnreported.shouldPoll, true);
  assert.equal(chosenUnreported.shouldWarnOnProceed, false);
  assert.equal(chosenUnreported.shouldWarnOnClose, true);

  const chosenReported = deriveMachineOnboardingState({
    tokenIssued: true,
    machines,
    machinesReady: true,
    known,
    selection: "m-new-1",
    refreshed: false,
  });
  assert.equal(chosenReported.selected?.id, "m-new-1");
  assert.equal(chosenReported.phase, "reported");
  assert.equal(chosenReported.shouldPoll, false);
  assert.equal(chosenReported.shouldWarnOnProceed, false);
  assert.equal(chosenReported.shouldWarnOnClose, true);
});

test("AddMachine opens the conservative picker once polling refreshes after an unready issuance baseline", () => {
  const machines = [
    { id: "m-1", name: "Workstation", attached: true, reported: true },
  ];

  const beforePoll = deriveMachineOnboardingState({
    tokenIssued: true,
    machines: [],
    machinesReady: false,
    known: undefined,
    selection: "",
    refreshed: false,
  });
  assert.equal(beforePoll.phase, "waiting");
  assert.equal(beforePoll.showPicker, false);
  assert.equal(beforePoll.shouldPoll, true);
  assert.equal(beforePoll.shouldWarnOnProceed, true);
  assert.equal(beforePoll.shouldWarnOnClose, true);

  const stillNotRefreshed = deriveMachineOnboardingState({
    tokenIssued: true,
    machines,
    machinesReady: true,
    known: undefined,
    selection: "",
    refreshed: false,
  });
  assert.equal(stillNotRefreshed.showPicker, false);
  assert.equal(stillNotRefreshed.shouldPoll, true);

  const afterPollRefresh = deriveMachineOnboardingState({
    tokenIssued: true,
    machines,
    machinesReady: true,
    known: undefined,
    selection: "",
    refreshed: true,
  });
  assert.equal(afterPollRefresh.phase, "waiting");
  assert.equal(afterPollRefresh.selected, undefined);
  assert.equal(afterPollRefresh.showPicker, true);
  assert.equal(afterPollRefresh.shouldPoll, true);
  assert.equal(afterPollRefresh.shouldWarnOnProceed, true);
  assert.equal(afterPollRefresh.shouldWarnOnClose, true);

  const afterManualSelection = deriveMachineOnboardingState({
    tokenIssued: true,
    machines,
    machinesReady: true,
    known: undefined,
    selection: "m-1",
    refreshed: true,
  });
  assert.equal(afterManualSelection.phase, "reported");
  assert.equal(afterManualSelection.selected?.id, "m-1");
  assert.equal(afterManualSelection.showPicker, true);
  assert.equal(afterManualSelection.shouldPoll, false);
  assert.equal(afterManualSelection.shouldWarnOnProceed, false);
  assert.equal(afterManualSelection.shouldWarnOnClose, true);
});

test("Agent onboarding suppresses close warning once credential activates and stops polling once online", () => {
  const waiting = deriveAgentOnboardingState({
    codeIssued: true,
    agent: {
      name: "Release helper",
      credential_active: false,
      presence: "offline",
    },
  });
  assert.equal(waiting.phase, "waiting");
  assert.equal(waiting.connected, false);
  assert.equal(waiting.shouldPoll, true);
  assert.equal(waiting.shouldWarnOnClose, true);

  const activatedOffline = deriveAgentOnboardingState({
    codeIssued: true,
    agent: {
      name: "Release helper",
      credential_active: true,
      presence: "offline",
    },
  });
  assert.equal(activatedOffline.phase, "connected");
  assert.equal(activatedOffline.connected, true);
  assert.equal(activatedOffline.presence, "offline");
  assert.equal(activatedOffline.shouldPoll, true);
  assert.equal(activatedOffline.shouldWarnOnClose, false);

  const online = deriveAgentOnboardingState({
    codeIssued: true,
    agent: {
      name: "Release helper",
      credential_active: true,
      presence: "online",
    },
  });
  assert.equal(online.phase, "online");
  assert.equal(online.connected, true);
  assert.equal(online.presence, "online");
  assert.equal(online.shouldPoll, false);
  assert.equal(online.shouldWarnOnClose, false);
});

test("CopyAgentInstructions supports manual preview toggle, transient copied feedback, and clipboard failure fallback", () => {
  let state = initialPromptCopyState();
  assert.deepEqual(state, { status: "idle", previewOpen: false });

  state = togglePromptPreview(state);
  assert.deepEqual(state, { status: "idle", previewOpen: true });

  state = applyPromptCopyResult(state, true);
  assert.deepEqual(state, { status: "copied", previewOpen: true });

  state = resetCopiedFeedback(state);
  assert.deepEqual(state, { status: "idle", previewOpen: true });

  state = togglePromptPreview(state);
  assert.deepEqual(state, { status: "idle", previewOpen: false });

  state = applyPromptCopyResult(state, false);
  assert.deepEqual(state, { status: "failed", previewOpen: true });

  assert.deepEqual(resetCopiedFeedback(state), {
    status: "failed",
    previewOpen: true,
  });
});

test("visibility polling pauses while hidden, refreshes on return, avoids overlap, and cleans up on dispose", async () => {
  const scheduled = new Map();
  let nextId = 1;
  const clock = {
    setTimeout(fn, ms) {
      const id = nextId++;
      scheduled.set(id, { fn, ms });
      return id;
    },
    clearTimeout(id) {
      scheduled.delete(id);
    },
  };

  let hidden = false;
  const listeners = new Set();
  const visibility = {
    get hidden() {
      return hidden;
    },
    addEventListener(type, listener) {
      assert.equal(type, "visibilitychange");
      listeners.add(listener);
    },
    removeEventListener(type, listener) {
      assert.equal(type, "visibilitychange");
      listeners.delete(listener);
    },
  };

  let calls = 0;
  let resolveSlow;
  let failNext = false;
  const errors = [];
  let successes = 0;

  const stop = startVisibilityPolling({
    intervalMs: 2500,
    visibility,
    clock,
    onError: (error) => errors.push(error),
    onSuccess: () => {
      successes += 1;
    },
    poll: () => {
      calls += 1;
      if (failNext) {
        failNext = false;
        return Promise.reject(new Error("transient network blip"));
      }
      if (calls === 1) {
        return new Promise((resolve) => {
          resolveSlow = resolve;
        });
      }
      return Promise.resolve();
    },
  });

  // Initial tick scheduled at 2500ms.
  assert.equal(scheduled.size, 1);
  const [[firstId, firstTimer]] = [...scheduled.entries()];
  assert.equal(firstTimer.ms, 2500);

  // Trigger first slow poll; visibility bounce while in-flight must not overlap.
  scheduled.delete(firstId);
  firstTimer.fn();
  assert.equal(calls, 1);
  assert.equal(scheduled.size, 0);

  hidden = true;
  for (const listener of listeners) listener();
  hidden = false;
  for (const listener of listeners) listener();
  assert.equal(calls, 1);

  resolveSlow();
  await Promise.resolve();
  await Promise.resolve();
  assert.equal(successes, 1);
  assert.equal(scheduled.size, 1);

  // Hiding clears the scheduled timer.
  hidden = true;
  for (const listener of listeners) listener();
  assert.equal(scheduled.size, 0);

  // Returning visible triggers an immediate poll and handles transient errors cleanly.
  failNext = true;
  hidden = false;
  for (const listener of listeners) listener();
  await Promise.resolve();
  await Promise.resolve();
  assert.equal(calls, 2);
  assert.equal(errors.length, 1);
  assert.equal(scheduled.size, 1);

  // Disposing clears timer and detaches visibility listener.
  stop();
  assert.equal(scheduled.size, 0);
  assert.equal(listeners.size, 0);
});

test("local and cloud setup context round-trips through Machines and returns to the selected Agent source", () => {
  const orgId = "00000000-0000-4000-8000-000000000001";
  const spaceId = "00000000-0000-4000-8000-000000000002";
  const machine = "00000000-0000-4000-8000-000000000003";
  const organizations = [
    {
      organization_id: orgId,
      role: "owner",
      workspaces: [
        { workspace_id: spaceId, effective_role: "admin", lifecycle: "active" },
      ],
    },
  ];
  const tenancy = "multi_organization";
  const w = `/${orgId}/${spaceId}/settings`;
  for (const setup of ["local", "cloud"]) {
    const alias = resolveSettings(
      `${w}/machines`,
      `?connection=${machine}&setup=${setup}&return=agents`,
      tenancy,
      organizations,
    );
    assert.equal(
      alias.redirect,
      `/organization/${orgId}/settings/machines?machine=${machine}&workspace=${spaceId}&setup=${setup}&return=agents`,
    );
    const path = `/${orgId}/${spaceId}/agents`;
    const work = resolveWorkspace(path, tenancy, organizations);
    assert.equal(work.section, "agents");
    assert.equal(work.workspace.workspace_id, spaceId);
    assert.equal(
      agentsRedirect(
        {
          pathname: path,
          search: `?machine=${machine}&add=1`,
          hash: "#source",
        },
        tenancy,
        work,
      ),
      null,
    );
    assert.equal(
      workspaceReturn(
        `${path}?machine=${machine}&add=1#source`,
        tenancy,
        work.org,
        work.workspace,
      ),
      `${path}?machine=${machine}#source`,
    );
  }
});
