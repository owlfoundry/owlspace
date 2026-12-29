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

test("AddMachine binds strictly to the setup_id receipt and ignores unrelated concurrent machines", () => {
  const existing = {
    id: "m-old-1",
    name: "Old Desktop",
    workspaceIds: ["workspace"],
    credentialActive: true,
    reported: true,
  };
  const concurrentOther = {
    id: "m-other-b",
    name: "Other Device B",
    workspaceIds: ["workspace"],
    credentialActive: true,
    reported: true,
    runtimes: [{ harness: "claude", available_channels: ["headless-stream"] }],
  };

  // Even when a brand new machine appears in the org list, setup A stays waiting
  // until setup A's own receipt returns redeemed_machine_id.
  const waiting = deriveMachineOnboardingState({
    setupId: "setup-a",
    receiptStatus: "pending",
    redeemedMachineId: undefined,
    machines: [existing, concurrentOther],
  });
  assert.equal(waiting.phase, "waiting");
  assert.equal(waiting.machine, undefined);
  assert.equal(waiting.shouldPollReceipt, true);
  assert.equal(waiting.shouldPollMachines, false);

  // Once setup A's receipt returns machA before the org list refreshes,
  // receipt polling stops and machine polling starts.
  const loadingSummary = deriveMachineOnboardingState({
    setupId: "setup-a",
    receiptStatus: "redeemed",
    redeemedMachineId: "m-new-a",
    machines: [existing, concurrentOther],
  });
  assert.equal(loadingSummary.phase, "enrolled");
  assert.equal(loadingSummary.machine, undefined);
  assert.equal(loadingSummary.shouldPollReceipt, false);
  assert.equal(loadingSummary.shouldPollMachines, true);

  const enrolledA = {
    id: "m-new-a",
    name: "Studio MacBook",
    workspaceIds: ["workspace"],
    credentialActive: true,
    reported: false,
  };
  const awaitingReport = deriveMachineOnboardingState({
    setupId: "setup-a",
    receiptStatus: "redeemed",
    redeemedMachineId: "m-new-a",
    machines: [existing, concurrentOther, enrolledA],
  });
  assert.equal(awaitingReport.phase, "enrolled");
  assert.equal(awaitingReport.machine?.id, "m-new-a");
  assert.equal(awaitingReport.shouldPollReceipt, false);
  assert.equal(awaitingReport.shouldPollMachines, true);

  const reportedVerified = deriveMachineOnboardingState({
    setupId: "setup-a",
    receiptStatus: "redeemed",
    redeemedMachineId: "m-new-a",
    machines: [
      existing,
      concurrentOther,
      {
        ...enrolledA,
        reported: true,
        runtimes: [
          {
            harness: "claude",
            version: "1.0.2",
            available_channels: ["headless-stream"],
          },
        ],
      },
    ],
  });
  assert.equal(reportedVerified.phase, "reported");
  assert.equal(reportedVerified.machine?.id, "m-new-a");
  assert.equal(reportedVerified.runtimeDiagnosis, "verified");
  assert.deepEqual(reportedVerified.unverifiedHarnesses, []);
  assert.equal(reportedVerified.shouldPollReceipt, false);
  assert.equal(reportedVerified.shouldPollMachines, false);
});

test("AddMachine distinguishes empty reports, unverified installations, revoked credentials, expiry, and 404 unavailable receipts", () => {
  const emptyReport = deriveMachineOnboardingState({
    setupId: "setup-1",
    receiptStatus: "redeemed",
    redeemedMachineId: "m-1",
    machines: [
      {
        id: "m-1",
        name: "Bare Host",
        workspaceIds: ["workspace"],
        credentialActive: true,
        reported: true,
        runtimes: [],
      },
    ],
  });
  assert.equal(emptyReport.phase, "reported");
  assert.equal(emptyReport.runtimeDiagnosis, "empty");
  assert.equal(emptyReport.shouldPollMachines, false);

  const unverifiedOnly = deriveMachineOnboardingState({
    setupId: "setup-1",
    receiptStatus: "redeemed",
    redeemedMachineId: "m-1",
    machines: [
      {
        id: "m-1",
        name: "Dev Laptop",
        workspaceIds: ["workspace"],
        credentialActive: true,
        reported: true,
        runtimes: [{ harness: "codex", available_channels: [] }],
      },
    ],
  });
  assert.equal(unverifiedOnly.phase, "reported");
  assert.equal(unverifiedOnly.runtimeDiagnosis, "unverified_only");
  assert.deepEqual(unverifiedOnly.unverifiedHarnesses, ["codex"]);

  const partial = deriveMachineOnboardingState({
    setupId: "setup-1",
    receiptStatus: "redeemed",
    redeemedMachineId: "m-1",
    machines: [
      {
        id: "m-1",
        name: "Dev Laptop",
        workspaceIds: ["workspace"],
        credentialActive: true,
        reported: true,
        runtimes: [
          { harness: "claude", available_channels: ["headless-stream"] },
          { harness: "codex", available_channels: [] },
        ],
      },
    ],
  });
  assert.equal(partial.runtimeDiagnosis, "partial_verified");
  assert.deepEqual(partial.unverifiedHarnesses, ["codex"]);

  const revoked = deriveMachineOnboardingState({
    setupId: "setup-1",
    receiptStatus: "redeemed",
    redeemedMachineId: "m-1",
    machines: [
      {
        id: "m-1",
        name: "Revoked Host",
        workspaceIds: [],
        credentialActive: false,
        reported: false,
      },
    ],
  });
  assert.equal(revoked.phase, "revoked");
  assert.equal(revoked.shouldPollReceipt, false);
  assert.equal(revoked.shouldPollMachines, false);
  assert.equal(revoked.canRetryIssue, true);

  for (const status of ["expired", "unavailable"]) {
    const terminal = deriveMachineOnboardingState({
      setupId: "setup-1",
      receiptStatus: status,
      redeemedMachineId: undefined,
      machines: [],
    });
    assert.equal(terminal.phase, status);
    assert.equal(terminal.shouldPollReceipt, false);
    assert.equal(terminal.shouldPollMachines, false);
    assert.equal(terminal.canRetryIssue, true);
  }
});

test("Agent onboarding separates credential activation, live presence, observed runtime, reply eligibility, revocation, removal, expiry, and access loss", () => {
  const waiting = deriveAgentOnboardingState({
    codeIssued: true,
    hasCode: true,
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

  // Never fall into a code-less waiting state if the code has been scrubbed.
  const codeLess = deriveAgentOnboardingState({
    codeIssued: true,
    hasCode: false,
    agent: {
      name: "Release helper",
      credential_active: false,
      presence: "offline",
    },
  });
  assert.equal(codeLess.phase, "expired");
  assert.equal(codeLess.shouldPoll, false);
  assert.equal(codeLess.canRegenerate, true);

  const expired = deriveAgentOnboardingState({
    codeIssued: true,
    expired: true,
    agent: {
      name: "Release helper",
      credential_active: false,
      presence: "offline",
    },
  });
  assert.equal(expired.phase, "expired");
  assert.equal(expired.shouldPoll, false);
  assert.equal(expired.shouldWarnOnClose, false);
  assert.equal(expired.canRegenerate, true);

  // Credential revoked after activation never reverts to waiting.
  const revoked = deriveAgentOnboardingState({
    codeIssued: true,
    hasCode: false,
    wasActivated: true,
    agent: {
      name: "Release helper",
      credential_active: false,
      presence: "offline",
    },
  });
  assert.equal(revoked.phase, "revoked");
  assert.equal(revoked.shouldPoll, false);
  assert.equal(revoked.shouldWarnOnClose, false);
  assert.equal(revoked.canRegenerate, true);

  // Target Agent removed from a successful binding snapshot never reverts to waiting.
  const removed = deriveAgentOnboardingState({
    codeIssued: true,
    hasCode: false,
    wasActivated: true,
    agentMissing: true,
    agent: undefined,
  });
  assert.equal(removed.phase, "removed");
  assert.equal(removed.shouldPoll, false);
  assert.equal(removed.shouldWarnOnClose, false);
  assert.equal(removed.canRegenerate, false);

  const accessLostState = deriveAgentOnboardingState({
    codeIssued: true,
    accessLost: true,
    agent: undefined,
  });
  assert.equal(accessLostState.phase, "access_lost");
  assert.equal(accessLostState.shouldPoll, false);
  assert.equal(accessLostState.shouldWarnOnClose, false);

  // Offline or unknown presence with a historical runtime report never implies live availability.
  for (const presence of ["offline", "unknown"]) {
    const notLive = deriveAgentOnboardingState({
      codeIssued: true,
      hasCode: false,
      wasActivated: true,
      agent: {
        name: "Release helper",
        credential_active: true,
        presence,
        dm_eligible: true,
        response_eligible: true,
        owner_can_write: true,
        delivery_purposes: ["attention"],
        observed_runtime_state: {
          config_source: "local_override",
          effective: { harness: "claude", channel: "headless-stream" },
          reported_at: "2026-12-27T00:00:00Z",
        },
      },
    });
    assert.equal(notLive.phase, "connected");
    assert.equal(notLive.connected, true);
    assert.equal(notLive.presence, presence);
    assert.equal(notLive.canReply, false);
    assert.equal(notLive.shouldPoll, true);
    assert.equal(notLive.shouldWarnOnClose, false);
  }

  // Online presence without an observed runtime must NOT report canReply.
  const onlineWithoutRuntime = deriveAgentOnboardingState({
    codeIssued: true,
    agent: {
      name: "Release helper",
      credential_active: true,
      presence: "online",
      dm_eligible: true,
      response_eligible: true,
      observed_runtime_state: {
        config_source: "auto_detected",
        effective: { harness: null, channel: null },
        reported_at: "2026-12-27T00:00:00Z",
      },
    },
  });
  assert.equal(onlineWithoutRuntime.phase, "online");
  assert.equal(onlineWithoutRuntime.runtimeReported, false);
  assert.equal(onlineWithoutRuntime.replyEligibility, "eligible");
  assert.equal(onlineWithoutRuntime.canReply, false);
  assert.equal(onlineWithoutRuntime.shouldPoll, false);

  // response_eligible=false without owner_can_write=false or missing attention stays neutral ("ineligible").
  const onlineIneligible = deriveAgentOnboardingState({
    codeIssued: true,
    agent: {
      name: "Release helper",
      credential_active: true,
      presence: "online",
      dm_eligible: true,
      response_eligible: false,
      owner_can_write: true,
      delivery_purposes: ["attention"],
      observed_runtime_state: {
        config_source: "local_override",
        effective: { harness: "claude", channel: "headless-stream" },
        reported_at: "2026-12-27T00:00:00Z",
      },
    },
  });
  assert.equal(onlineIneligible.phase, "online");
  assert.equal(onlineIneligible.runtimeReported, true);
  assert.equal(onlineIneligible.observedHarness, "claude");
  assert.equal(onlineIneligible.observedChannel, "headless-stream");
  assert.equal(onlineIneligible.runtimeSource, "local_override");
  assert.equal(onlineIneligible.replyEligibility, "ineligible");
  assert.equal(onlineIneligible.canReply, false);

  // owner_can_write=false with an observed runtime must NOT report canReply.
  const ownerReadOnly = deriveAgentOnboardingState({
    codeIssued: true,
    agent: {
      name: "Release helper",
      credential_active: true,
      presence: "online",
      dm_eligible: true,
      response_eligible: false,
      owner_can_write: false,
      delivery_purposes: ["attention"],
      observed_runtime_state: {
        config_source: "local_override",
        effective: { harness: "claude", channel: "headless-stream" },
        reported_at: "2026-12-27T00:00:00Z",
      },
    },
  });
  assert.equal(ownerReadOnly.replyEligibility, "owner_read_only");
  assert.equal(ownerReadOnly.canReply, false);

  // Missing attention capability with an observed runtime must NOT report canReply.
  const noAttention = deriveAgentOnboardingState({
    codeIssued: true,
    agent: {
      name: "Release helper",
      credential_active: true,
      presence: "online",
      dm_eligible: true,
      response_eligible: false,
      owner_can_write: true,
      delivery_purposes: ["work", "automation"],
      observed_runtime_state: {
        config_source: "local_override",
        effective: { harness: "claude", channel: "headless-stream" },
        reported_at: "2026-12-27T00:00:00Z",
      },
    },
  });
  assert.equal(noAttention.replyEligibility, "no_attention");
  assert.equal(noAttention.canReply, false);

  // Active credential + online + observed runtime + dm_eligible + response_eligible proves reply eligibility.
  const ready = deriveAgentOnboardingState({
    codeIssued: true,
    agent: {
      name: "Release helper",
      credential_active: true,
      presence: "online",
      dm_eligible: true,
      response_eligible: true,
      owner_can_write: true,
      delivery_purposes: ["attention"],
      observed_runtime_state: {
        config_source: "local_override",
        effective: { harness: "claude", channel: "headless-stream" },
        reported_at: "2026-12-27T00:00:00Z",
      },
    },
  });
  assert.equal(ready.phase, "online");
  assert.equal(ready.dmEligible, true);
  assert.equal(ready.replyEligibility, "eligible");
  assert.equal(ready.canReply, true);
  assert.equal(ready.shouldPoll, false);
  assert.equal(ready.shouldWarnOnClose, false);

  // Missing or false dm_eligible fails closed: never promises DM or live reply readiness.
  for (const dmEligible of [false, undefined]) {
    const blocked = deriveAgentOnboardingState({
      codeIssued: true,
      agent: {
        name: "No Read helper",
        credential_active: true,
        presence: "online",
        dm_eligible: dmEligible,
        response_eligible: true,
        owner_can_write: true,
        delivery_purposes: ["attention"],
        observed_runtime_state: {
          config_source: "local_override",
          effective: { harness: "claude", channel: "headless-stream" },
          reported_at: "2026-12-27T00:00:00Z",
        },
      },
    });
    assert.equal(blocked.phase, "online");
    assert.equal(blocked.dmEligible, false);
    assert.equal(blocked.canReply, false);
  }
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
