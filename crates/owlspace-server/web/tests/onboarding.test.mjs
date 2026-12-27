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
  hasVerifiedFirstReply,
  initialPromptCopyState,
  resetCopiedFeedback,
  startVisibilityPolling,
  togglePromptPreview,
} from "../src/pages/fleet/onboarding-state.ts";

test("AddMachine binds strictly to the setup_id receipt and ignores unrelated concurrent machines", () => {
  const existing = {
    id: "m-old-1",
    name: "Old Desktop",
    attached: true,
    credentialActive: true,
    reported: true,
  };
  const concurrentOther = {
    id: "m-other-b",
    name: "Other Device B",
    attached: true,
    credentialActive: true,
    reported: true,
    runtimes: [{ harness: "claude", availableChannels: ["headless-stream"] }],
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
    attached: true,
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
            availableChannels: ["headless-stream"],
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
        attached: true,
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
        attached: true,
        credentialActive: true,
        reported: true,
        runtimes: [{ harness: "codex", availableChannels: [] }],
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
        attached: true,
        credentialActive: true,
        reported: true,
        runtimes: [
          { harness: "claude", availableChannels: ["headless-stream"] },
          { harness: "codex", availableChannels: [] },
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
        attached: false,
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

test("Agent onboarding separates credential activation, online presence, observed runtime, write grant, expiry, and access loss", () => {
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

  const accessLostState = deriveAgentOnboardingState({
    codeIssued: true,
    accessLost: true,
    agent: undefined,
  });
  assert.equal(accessLostState.phase, "access_lost");
  assert.equal(accessLostState.shouldPoll, false);
  assert.equal(accessLostState.shouldWarnOnClose, false);

  const activatedOffline = deriveAgentOnboardingState({
    codeIssued: true,
    agent: {
      name: "Release helper",
      credential_active: true,
      presence: "offline",
      response_eligible: true,
      observed_runtime_state: null,
    },
  });
  assert.equal(activatedOffline.phase, "connected");
  assert.equal(activatedOffline.connected, true);
  assert.equal(activatedOffline.presence, "offline");
  assert.equal(activatedOffline.canReply, false);
  assert.equal(activatedOffline.shouldPoll, true);
  assert.equal(activatedOffline.shouldWarnOnClose, false);

  // Online presence without an observed runtime must NOT report canReply.
  const onlineWithoutRuntime = deriveAgentOnboardingState({
    codeIssued: true,
    agent: {
      name: "Release helper",
      credential_active: true,
      presence: "online",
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
  assert.equal(onlineWithoutRuntime.needsRuntimeQualification, true);
  assert.equal(onlineWithoutRuntime.canReply, false);
  assert.equal(onlineWithoutRuntime.shouldPoll, false);

  // Online with observed runtime but missing write grant cannot reply.
  const onlineNoWrite = deriveAgentOnboardingState({
    codeIssued: true,
    agent: {
      name: "Release helper",
      credential_active: true,
      presence: "online",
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
  assert.equal(onlineNoWrite.phase, "online");
  assert.equal(onlineNoWrite.runtimeReported, true);
  assert.equal(onlineNoWrite.observedHarness, "claude");
  assert.equal(onlineNoWrite.observedChannel, "headless-stream");
  assert.equal(onlineNoWrite.runtimeSource, "local_override");
  assert.equal(onlineNoWrite.missingReplyWrite, true);
  assert.equal(onlineNoWrite.canReply, false);

  // Active credential + online + observed runtime + response_eligible proves reply eligibility.
  const ready = deriveAgentOnboardingState({
    codeIssued: true,
    agent: {
      name: "Release helper",
      credential_active: true,
      presence: "online",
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
  assert.equal(ready.canReply, true);
  assert.equal(ready.needsRuntimeQualification, false);
  assert.equal(ready.missingReplyWrite, false);
  assert.equal(ready.shouldPoll, false);
  assert.equal(ready.shouldWarnOnClose, false);
});

test("hasVerifiedFirstReply requires a durable subsequent target-Agent message in the same DM and thread epoch", () => {
  const query = {
    channelId: "dm-1",
    threadEpoch: 2,
    agentId: "agent-target",
    afterSeq: 5,
  };

  assert.equal(hasVerifiedFirstReply([], query), false);
  assert.equal(
    hasVerifiedFirstReply(
      [
        // Human message after seq 5
        {
          channel_id: "dm-1",
          thread_epoch: 2,
          entry_kind: "message",
          seq: 6,
          author_principal_id: null,
        },
        // Wrong Agent
        {
          channel_id: "dm-1",
          thread_epoch: 2,
          entry_kind: "message",
          seq: 7,
          author_principal_id: "agent-other",
        },
        // Wrong epoch
        {
          channel_id: "dm-1",
          thread_epoch: 1,
          entry_kind: "message",
          seq: 8,
          author_principal_id: "agent-target",
        },
        // Wrong channel
        {
          channel_id: "dm-2",
          thread_epoch: 2,
          entry_kind: "message",
          seq: 9,
          author_principal_id: "agent-target",
        },
        // Context divider
        {
          channel_id: "dm-1",
          thread_epoch: 2,
          entry_kind: "context_divider",
          seq: 10,
          author_principal_id: "agent-target",
        },
        // Deleted reply
        {
          channel_id: "dm-1",
          thread_epoch: 2,
          entry_kind: "message",
          seq: 11,
          deleted_at: "2026-12-27T00:00:01Z",
          author_principal_id: "agent-target",
        },
        // Earlier seq <= 5
        {
          channel_id: "dm-1",
          thread_epoch: 2,
          entry_kind: "message",
          seq: 5,
          author_principal_id: "agent-target",
        },
      ],
      query,
    ),
    false,
  );

  assert.equal(
    hasVerifiedFirstReply(
      [
        {
          channel_id: "dm-1",
          thread_epoch: 2,
          entry_kind: "message",
          seq: 6,
          author_principal_id: "agent-target",
        },
      ],
      query,
    ),
    true,
  );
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
