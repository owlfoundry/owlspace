import { accountKey, workspaceKey } from "../src/api/query-keys.ts";
import assert from "node:assert/strict";
import { setImmediate, setTimeout as delay } from "node:timers/promises";
import { test } from "node:test";
import { act, createElement as h, useState } from "react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { MemoryRouter, useLocation, useNavigate } from "react-router";
import { lifecycleHarness } from "./lifecycle-harness.mjs";
import { createTestDom } from "./test-dom.mjs";

const oid = "0194f320-0001-7000-8000-000000000001";
const oid2 = "0194f320-0001-7000-8000-000000000002";
const wid = "0194f320-0002-7000-8000-000000000001";
const wid2 = "0194f320-0002-7000-8000-000000000002";
const accAlex = "0194f320-0003-7000-8000-000000000001";
const accMei = "0194f320-0003-7000-8000-000000000002";
const accSam = "0194f320-0003-7000-8000-000000000003";
const agReady = "0194f320-0004-7000-8000-000000000001";
const agOnlineNoCred = "0194f320-0004-7000-8000-000000000002";
const agOfflineReady = "0194f320-0004-7000-8000-000000000003";
const chGeneral = "0194f320-0005-7000-8000-000000000001";
const chExistingDm = "0194f320-0005-7000-8000-000000000002";
const chNewHumanDm = "0194f320-0005-7000-8000-000000000003";
const chNewAgentDm = "0194f320-0005-7000-8000-000000000004";
const mid = "0194f320-0006-7000-8000-000000000001";

const alexAvatar = `/api/browser/accounts/${accAlex}/avatar?v=a1b2c3d4`;
const meiAvatar = `/api/browser/accounts/${accMei}/avatar?v=e5f6a7b8`;

const mockMatchMedia = () => ({
  matches: true,
  media: "",
  addEventListener() {},
  removeEventListener() {},
});

const openProfileDm = async (dom, row) => {
  await act(async () => {
    dom.reactProps(row).onClick({ currentTarget: row });
    await setImmediate();
  });
  const open = dom.findAll(
    dom.container,
    (el) => el.tagName === "BUTTON" && el.textContent === "Open DM",
  )[0];
  assert.ok(open, `Expected a DM action in the profile for ${row.textContent}`);
  await act(async () => {
    dom.reactProps(open).onClick();
    await setImmediate();
  });
};

test("trustedAvatarUrl accepts only same-origin account avatar routes and Avatar falls back on untrusted or errored images", async (t) => {
  const dom = createTestDom();
  const { vite, root } = await lifecycleHarness(
    t,
    { HTMLElement: dom.HTMLElement, matchMedia: mockMatchMedia },
    { dom },
  );
  const { trustedAvatarUrl } = await vite.ssrLoadModule("/src/api/avatar.ts");
  const { Avatar } = await vite.ssrLoadModule(
    "/src/components/ui/Identity.tsx",
  );

  assert.equal(
    trustedAvatarUrl(alexAvatar, "https://owlspace.app"),
    alexAvatar,
  );
  assert.equal(
    trustedAvatarUrl(
      `https://avatars.githubusercontent.com/u/42`,
      "https://owlspace.app",
    ),
    null,
  );
  assert.equal(
    trustedAvatarUrl(
      `//evil.example/api/browser/accounts/${accAlex}/avatar`,
      "https://owlspace.app",
    ),
    null,
  );
  assert.equal(
    trustedAvatarUrl("data:image/png;base64,AAAA", "https://owlspace.app"),
    null,
  );
  assert.equal(
    trustedAvatarUrl(
      "/api/browser/accounts/not-a-uuid/avatar",
      "https://owlspace.app",
    ),
    null,
  );
  assert.equal(
    trustedAvatarUrl(
      `/api/browser/accounts/${accAlex}/avatar/../../other`,
      "https://owlspace.app",
    ),
    null,
  );
  assert.equal(trustedAvatarUrl(null, "https://owlspace.app"), null);

  let setSrc;
  function Host() {
    const [src, update] = useState(alexAvatar);
    setSrc = update;
    return h(Avatar, { name: "Alex Chen", src });
  }

  try {
    await act(() => root.render(h(Host)));
    const imgs = () => dom.findAll(dom.container, (el) => el.tagName === "IMG");
    assert.equal(imgs().length, 1);
    assert.equal(imgs()[0].getAttribute("src"), alexAvatar);

    // Image load failure falls back cleanly to initial letter.
    await act(() => dom.reactProps(imgs()[0]).onError());
    assert.equal(imgs().length, 0);
    assert.equal(dom.container.textContent, "A");

    // Switching to a fresh trusted URL clears the failed state.
    await act(() => setSrc(meiAvatar));
    assert.equal(imgs().length, 1);
    assert.equal(imgs()[0].getAttribute("src"), meiAvatar);

    // Untrusted external URL renders initial fallback, never an external <img>.
    await act(() => setSrc("https://evil.example/avatar.png"));
    assert.equal(imgs().length, 0);
    assert.equal(dom.container.textContent, "A");
  } finally {
    await act(() => root.unmount());
  }
});

test("conversation-directory separates Agent presence from DM availability and respects Viewer rules", async (t) => {
  const { vite } = await lifecycleHarness(t);
  const { agentDmState, humanDmState } = await vite.ssrLoadModule(
    "/src/pages/discussions/conversation-directory.ts",
  );

  const channels = [
    {
      id: chExistingDm,
      kind: "human_dm",
      human_low_account_id: accAlex,
      human_high_account_id: accMei,
      can_send: true,
      has_unread: false,
      has_unread_mention: false,
    },
  ];

  // Self cannot start a DM with self.
  assert.deepEqual(
    humanDmState({
      person: { account_id: accAlex },
      account: accAlex,
      channels,
      readOnly: false,
      callerRostered: true,
    }),
    { kind: "self" },
  );

  // Existing human DM reuses the channel without creating.
  const existing = humanDmState({
    person: { account_id: accMei },
    account: accAlex,
    channels,
    readOnly: false,
    callerRostered: true,
  });
  assert.equal(existing.kind, "existing");
  assert.equal(existing.channel.id, chExistingDm);
  assert.equal(existing.viewOnly, false);

  // Rostered viewer can start a new human DM when workspace is active.
  assert.deepEqual(
    humanDmState({
      person: { account_id: accSam },
      account: accAlex,
      channels,
      readOnly: false,
      callerRostered: true,
    }),
    { kind: "start" },
  );

  // Online Agent WITHOUT active credential is unavailable (online != available; backend rejects with 403).
  const onlineNoCred = agentDmState({
    agent: {
      agent_id: agOnlineNoCred,
      name: "Stale Runner",
      presence: "online",
      credential_active: false,
      owner_can_write: true,
      delivery_purposes: ["attention"],
      dispatch_eligible: false,
      response_eligible: false,
    },
    machineKind: "local_daemon",
    account: accAlex,
    channels,
    readOnly: false,
    isViewer: false,
  });
  assert.equal(onlineNoCred.kind, "unavailable");
  assert.equal(onlineNoCred.status, "unavailable");
  assert.equal(onlineNoCred.reasonKey, "runtime.noActiveCredential");

  // Counterexample 1: Attention-only Agent with read+write has dispatch_eligible=false (automation-only)
  // and dm_eligible=true, response_eligible=true; it MUST remain DM-enabled, NOT disabled!
  const attentionOnly = agentDmState({
    agent: {
      agent_id: agReady,
      name: "Attention Only Reviewer",
      presence: "online",
      credential_active: true,
      dm_eligible: true,
      owner_can_write: true,
      delivery_purposes: ["attention"],
      dispatch_eligible: false,
      response_eligible: true,
      observed_runtime_state: {
        config_source: "auto_detected",
        reported_at: "2026-12-27T02:00:00Z",
        effective: { harness: "claude", channel: "stdio" },
      },
    },
    machineKind: "local_daemon",
    account: accAlex,
    channels,
    readOnly: false,
    isViewer: false,
  });
  assert.deepEqual(attentionOnly, {
    kind: "start",
    status: "can_reply",
    statusKey: "discussions.agentCanReply",
  });

  // Counterexample 2: dm_eligible=true with response_eligible=false (e.g., read-only Agent,
  // owner_can_write=false, or missing attention) MUST allow opening a new DM without falsely
  // promising replies or offline queuing.
  for (const variant of [
    {
      name: "Observer Agent",
      presence: "online",
      owner_can_write: true,
      delivery_purposes: ["attention"],
      dispatch_eligible: false,
      response_eligible: false,
    },
    {
      name: "No Attention Agent",
      presence: "online",
      owner_can_write: false,
      delivery_purposes: [],
      dispatch_eligible: false,
      response_eligible: false,
    },
    {
      name: "Offline Read-Only Agent",
      presence: "offline",
      owner_can_write: true,
      delivery_purposes: ["attention"],
      dispatch_eligible: false,
      response_eligible: false,
    },
    {
      name: "Unknown Presence Agent",
      presence: "unknown",
      owner_can_write: true,
      delivery_purposes: ["attention"],
      dispatch_eligible: false,
      response_eligible: true,
    },
  ]) {
    const state = agentDmState({
      agent: {
        agent_id: agOnlineNoCred,
        credential_active: true,
        dm_eligible: true,
        ...variant,
      },
      machineKind: "local_daemon",
      account: accAlex,
      channels,
      readOnly: false,
      isViewer: false,
    });
    assert.deepEqual(state, {
      kind: "start",
      status: "can_message",
      statusKey: "discussions.agentCanMessage",
    });
  }

  // Online active Agent with dm_eligible=false or missing dm_eligible (fail-closed) MUST be
  // unavailable even when owner_can_write=true, delivery_purposes includes attention, and presence=online.
  for (const dmEligible of [false, undefined]) {
    const dmBlocked = agentDmState({
      agent: {
        agent_id: agOnlineNoCred,
        name: "No Grants Audit Agent",
        presence: "online",
        credential_active: true,
        dm_eligible: dmEligible,
        owner_can_write: true,
        delivery_purposes: ["attention"],
        dispatch_eligible: true,
        response_eligible: false,
      },
      machineKind: "local_daemon",
      account: accAlex,
      channels,
      readOnly: false,
      isViewer: false,
    });
    assert.deepEqual(dmBlocked, {
      kind: "unavailable",
      status: "unavailable",
      reasonKey: "runtime.messageDmUnavailable",
      statusKey: "runtime.messageDmUnavailable",
    });
  }

  // Counterexample 3 (Infra PG17 observation): Connected local daemon with credential_active=true,
  // dm_eligible=true, and response_eligible=true, but empty effective harness/channel MUST stay openable
  // (no hard cutoff for external/custom runners) while NOT promising Ready / Can reply.
  const connectedNoRuntime = agentDmState({
    agent: {
      agent_id: agReady,
      name: "Fresh Local Runner",
      presence: "online",
      credential_active: true,
      dm_eligible: true,
      owner_can_write: true,
      delivery_purposes: ["attention"],
      dispatch_eligible: false,
      response_eligible: true,
      observed_runtime_state: {
        config_source: "auto_detected",
        reported_at: "2026-12-27T02:00:00Z",
        effective: { harness: null, channel: null },
      },
    },
    machineKind: "local_daemon",
    account: accAlex,
    channels,
    readOnly: false,
    isViewer: false,
  });
  assert.deepEqual(connectedNoRuntime, {
    kind: "start",
    status: "no_runtime",
    statusKey: "discussions.agentNoRuntime",
  });

  // Managed service Agent with null observed_runtime_state remains openable and can_reply.
  const managedCloudAgent = agentDmState({
    agent: {
      agent_id: agReady,
      name: "Managed Cloud Agent",
      presence: "online",
      credential_active: true,
      dm_eligible: true,
      owner_can_write: true,
      delivery_purposes: ["attention"],
      dispatch_eligible: false,
      response_eligible: true,
      observed_runtime_state: null,
    },
    machineKind: "managed_service",
    account: accAlex,
    channels,
    readOnly: false,
    isViewer: false,
  });
  assert.deepEqual(managedCloudAgent, {
    kind: "start",
    status: "can_reply",
    statusKey: "discussions.agentCanReply",
  });

  // Existing server-visible Agent DM is governed by server readability and can_send (never shadowed by dm_eligible).
  const channelsWithAgentDm = [
    ...channels,
    {
      id: chNewAgentDm,
      kind: "dm",
      dm_user_account_id: accAlex,
      dm_agent_id: agReady,
      can_send: false,
      has_unread: false,
      has_unread_mention: false,
    },
  ];
  const existingReadOnlyAgentDm = agentDmState({
    agent: {
      agent_id: agReady,
      name: "Historical Agent",
      presence: "online",
      credential_active: true,
      dm_eligible: false,
      owner_can_write: true,
      delivery_purposes: ["attention"],
      dispatch_eligible: true,
      response_eligible: true,
    },
    machineKind: "local_daemon",
    account: accAlex,
    channels: channelsWithAgentDm,
    readOnly: false,
    isViewer: false,
  });
  assert.equal(existingReadOnlyAgentDm.kind, "existing");
  assert.equal(existingReadOnlyAgentDm.viewOnly, true);
  assert.equal(existingReadOnlyAgentDm.status, "read_only");
  assert.equal(
    existingReadOnlyAgentDm.statusKey,
    "discussions.readOnlyHistory",
  );

  // Existing Agent DM with can_send=true stays sendable even when new-DM dm_eligible=false.
  const existingSendableDmIneligibleNew = agentDmState({
    agent: {
      agent_id: agReady,
      name: "Existing DM Agent",
      presence: "online",
      credential_active: true,
      dm_eligible: false,
      owner_can_write: true,
      delivery_purposes: ["attention"],
      dispatch_eligible: false,
      response_eligible: false,
    },
    machineKind: "local_daemon",
    account: accAlex,
    channels: [
      ...channels,
      {
        id: chNewAgentDm,
        kind: "dm",
        dm_user_account_id: accAlex,
        dm_agent_id: agReady,
        can_send: true,
        has_unread: false,
        has_unread_mention: false,
      },
    ],
    readOnly: false,
    isViewer: false,
  });
  assert.equal(existingSendableDmIneligibleNew.kind, "existing");
  assert.equal(existingSendableDmIneligibleNew.viewOnly, false);
  assert.equal(existingSendableDmIneligibleNew.status, "can_message");

  // Suspended/archived non-viewer keeps read-only access to existing Agent DM history.
  const suspendedNonViewerExisting = agentDmState({
    agent: {
      agent_id: agReady,
      name: "Historical Agent",
      presence: "offline",
      credential_active: true,
      dm_eligible: false,
      owner_can_write: true,
      delivery_purposes: ["attention"],
      dispatch_eligible: false,
      response_eligible: false,
    },
    machineKind: "local_daemon",
    account: accAlex,
    channels: channelsWithAgentDm,
    readOnly: true,
    isViewer: false,
  });
  assert.equal(suspendedNonViewerExisting.kind, "existing");
  assert.equal(suspendedNonViewerExisting.viewOnly, true);
  assert.equal(suspendedNonViewerExisting.status, "read_only");

  // Viewer MUST NOT gain access to Agent DMs even if stale client channels cache holds an entry.
  const viewerAgent = agentDmState({
    agent: {
      agent_id: agReady,
      name: "Code Reviewer",
      presence: "online",
      credential_active: true,
      dm_eligible: true,
      owner_can_write: true,
      delivery_purposes: ["attention"],
      dispatch_eligible: true,
      response_eligible: true,
    },
    machineKind: "local_daemon",
    account: accAlex,
    channels: channelsWithAgentDm,
    readOnly: false,
    isViewer: true,
  });
  assert.equal(viewerAgent.kind, "unavailable");
  assert.equal(viewerAgent.reasonKey, "discussions.agentDmViewerRestricted");

  // Offline eligible Agent CAN still open a DM (queued offline).
  const offlineReady = agentDmState({
    agent: {
      agent_id: agOfflineReady,
      name: "Nightly Bot",
      presence: "offline",
      credential_active: true,
      dm_eligible: true,
      owner_can_write: true,
      delivery_purposes: ["attention"],
      dispatch_eligible: false,
      response_eligible: true,
    },
    machineKind: "local_daemon",
    account: accAlex,
    channels,
    readOnly: false,
    isViewer: false,
  });
  assert.deepEqual(offlineReady, {
    kind: "start",
    status: "queued_offline",
    statusKey: "discussions.agentQueuedOffline",
  });
});

test("Sidebar removes the + button from Direct messages while keeping Create Channel + and rendering trusted avatars", async (t) => {
  const dom = createTestDom();
  const { vite, root } = await lifecycleHarness(
    t,
    { HTMLElement: dom.HTMLElement, matchMedia: mockMatchMedia },
    { dom },
  );
  const { Sidebar } = await vite.ssrLoadModule("/src/shell/Sidebar.tsx");

  const org = {
    organization_id: oid,
    name: "OwlFoundry",
    role: "owner",
    suspended: false,
    workspaces: [
      {
        workspace_id: wid,
        name: "Studio",
        lifecycle: "active",
        effective_role: "admin",
        default_access: "write",
        is_default: true,
      },
    ],
  };
  const workspace = org.workspaces[0];
  const session = {
    account_id: accAlex,
    display_name: "Alex Chen",
    email: "alex@owlfoundry.org",
    avatar_url: alexAvatar,
    csrf_token: "csrf",
    organizations: [org],
  };

  try {
    await act(() =>
      root.render(
        h(
          MemoryRouter,
          { initialEntries: [`/${oid}/${wid}/channels/${chGeneral}`] },
          h(Sidebar, {
            org,
            workspace,
            tenancy: "multi_organization",
            section: "channels",
            reference: chGeneral,
            session,
            unread: 0,
            boards: [],
            discussions: [
              {
                id: chGeneral,
                kind: "public",
                name: "general",
                is_default: true,
                has_unread: false,
                has_unread_mention: false,
              },
              {
                id: chExistingDm,
                kind: "human_dm",
                human_low_account_id: accAlex,
                human_high_account_id: accMei,
                is_default: false,
                has_unread: true,
                has_unread_mention: false,
              },
            ],
            people: {
              roster: [
                {
                  account_id: accAlex,
                  display_name: "Alex Chen",
                  avatar_url: alexAvatar,
                  presence: "online",
                },
                {
                  account_id: accMei,
                  display_name: "Mei Lin",
                  avatar_url: meiAvatar,
                  presence: "online",
                },
              ],
              members: [],
              agents: [],
              fleet: [],
              fleetPending: false,
              fleetError: null,
              rosterPending: false,
              rosterError: null,
              agentsReady: true,
              refetchRoster: async () => {},
              refetchFleet: async () => {},
            },
            switcher: h("div", null, "Studio"),
            allowed: new Set(["inbox", "boards", "channels", "dms", "files"]),
            canCreateChannel: true,
            close: () => {},
            onSearch: () => {},
            onSignOut: () => {},
            signingOut: false,
            signOutNotice: null,
          }),
        ),
      ),
    );

    const addButtons = dom.findAll(dom.container, (el) =>
      (el.getAttribute("class") ?? "").includes("nav-add"),
    );
    assert.equal(addButtons.length, 1);
    assert.equal(addButtons[0].getAttribute("aria-label"), "Create Channel");
    assert.doesNotMatch(dom.container.textContent, /Open DM/);

    const imgs = dom.findAll(dom.container, (el) => el.tagName === "IMG");
    const srcs = imgs.map((el) => el.getAttribute("src"));
    assert.ok(srcs.includes(meiAvatar));
    assert.ok(srcs.includes(alexAvatar));
  } finally {
    await act(() => root.unmount());
  }
});

test("Discussions directory opens existing DMs from profiles, idempotently creates new human/agent DMs without auto-sending, fences workspace switches, and supports mobile Back from default channel", async (t) => {
  const dom = createTestDom();
  dom.window.matchMedia = () => ({ ...mockMatchMedia(), matches: false });
  const requests = [];
  let pendingSamDm = null;
  let failSamDm = false;

  const { vite, root } = await lifecycleHarness(
    t,
    {
      HTMLElement: dom.HTMLElement,
      matchMedia: dom.window.matchMedia,
      fetch: async (request) => {
        const url = new globalThis.URL(request.url);
        const path = url.pathname;
        requests.push({ method: request.method, path });

        if (path.endsWith("/auth/session")) {
          return globalThis.Response.json({
            account_id: accAlex,
            display_name: "Alex Chen",
            avatar_url: alexAvatar,
            csrf_token: "csrf-token",
            organizations: [],
          });
        }
        if (path.endsWith("/channels") && request.method === "GET") {
          return globalThis.Response.json([
            {
              id: chGeneral,
              kind: "public",
              name: "general",
              is_default: true,
              has_unread: false,
              has_unread_mention: false,
            },
            {
              id: chExistingDm,
              kind: "human_dm",
              human_low_account_id: accAlex,
              human_high_account_id: accMei,
              is_default: false,
              can_send: true,
              has_unread: false,
              has_unread_mention: false,
            },
          ]);
        }
        const channelSnapshot = (id) => {
          if (id === chGeneral) {
            return {
              id: chGeneral,
              kind: "public",
              name: "general",
              topic: "Team updates",
              instructions: "",
              is_default: true,
              posting_policy: "all_members",
              revision: 1,
              thread_epoch: 1,
              created_at: "2026-12-27T00:00:00Z",
              updated_at: "2026-12-27T00:00:00Z",
              members: [],
              agent_activities: [],
            };
          }
          if (id === chExistingDm || id === chNewHumanDm) {
            return {
              id,
              kind: "human_dm",
              human_low_account_id: accAlex,
              human_high_account_id: id === chExistingDm ? accMei : accSam,
              can_send: true,
              topic: "",
              instructions: "",
              is_default: false,
              revision: 1,
              thread_epoch: 1,
              created_at: "2026-12-27T00:00:00Z",
              updated_at: "2026-12-27T00:00:00Z",
              members: [],
              agent_activities: [],
            };
          }
          if (id === chNewAgentDm) {
            return {
              id: chNewAgentDm,
              kind: "dm",
              dm_user_account_id: accAlex,
              dm_agent_id: agOfflineReady,
              can_send: true,
              topic: "",
              instructions: "",
              is_default: false,
              revision: 1,
              thread_epoch: 1,
              created_at: "2026-12-27T00:00:00Z",
              updated_at: "2026-12-27T00:00:00Z",
              members: [],
              agent_activities: [],
            };
          }
          return null;
        };
        const msgMatch = /\/channels\/([^/]+)\/messages$/.exec(path);
        if (msgMatch && request.method === "GET") {
          return globalThis.Response.json({
            messages: [],
            has_earlier: false,
            has_more: false,
          });
        }
        const chanMatch = /\/channels\/([^/]+)$/.exec(path);
        if (chanMatch?.[1] && request.method === "GET") {
          const snap = channelSnapshot(chanMatch[1]);
          if (snap) return globalThis.Response.json(snap);
        }
        if (path.endsWith("/channel-creation-policy")) {
          return globalThis.Response.json({
            public: "members_and_admins",
            private: "members_and_admins",
          });
        }
        if (path.endsWith("/members")) {
          return globalThis.Response.json({
            members: [
              {
                account_id: accAlex,
                display_name: "Alex Chen",
                avatar_url: alexAvatar,
                presence: "online",
                principal_id: "0194f320-0007-7000-8000-000000000001",
              },
              {
                account_id: accMei,
                display_name: "Mei Lin",
                avatar_url: meiAvatar,
                presence: "online",
                principal_id: "0194f320-0007-7000-8000-000000000002",
              },
              {
                account_id: accSam,
                display_name: "Sam Park",
                avatar_url: null,
                presence: "offline",
                principal_id: "0194f320-0007-7000-8000-000000000003",
              },
            ],
            next_cursor: null,
          });
        }
        if (path.endsWith("/agents")) {
          return globalThis.Response.json([
            {
              machine: {
                machine_id: mid,
                name: "Studio Mac",
                kind: "local_daemon",
              },
              agents: [
                {
                  agent_id: agReady,
                  name: "Local Daemon Bot",
                  presence: "online",
                  credential_active: true,
                  dm_eligible: true,
                  owner_can_write: true,
                  delivery_purposes: ["attention"],
                  dispatch_eligible: false,
                  response_eligible: true,
                  observed_runtime_state: {
                    config_source: "auto_detected",
                    reported_at: "2026-12-27T02:00:00Z",
                    effective: { harness: null, channel: null },
                  },
                },
                {
                  agent_id: agOnlineNoCred,
                  name: "Unverified Online Bot",
                  presence: "online",
                  credential_active: false,
                  dm_eligible: false,
                  owner_can_write: true,
                  delivery_purposes: ["attention"],
                  dispatch_eligible: false,
                  response_eligible: false,
                },
                {
                  agent_id: "0194f320-0049-7000-8000-000000000000",
                  name: "No Read Audit Bot",
                  presence: "online",
                  credential_active: true,
                  dm_eligible: false,
                  owner_can_write: true,
                  delivery_purposes: ["attention"],
                  dispatch_eligible: false,
                  response_eligible: false,
                },
                {
                  agent_id: agOfflineReady,
                  name: "Queued Build Bot",
                  presence: "offline",
                  credential_active: true,
                  dm_eligible: true,
                  owner_can_write: true,
                  delivery_purposes: ["attention"],
                  dispatch_eligible: false,
                  response_eligible: true,
                },
              ],
            },
          ]);
        }
        if (path.endsWith(`/human-dms/${accSam}`) && request.method === "PUT") {
          if (pendingSamDm) {
            await pendingSamDm.promise;
          }
          if (failSamDm) {
            return new globalThis.Response("Service Unavailable", {
              status: 503,
            });
          }
          return globalThis.Response.json({
            id: chNewHumanDm,
            kind: "human_dm",
            human_low_account_id: accAlex,
            human_high_account_id: accSam,
          });
        }
        if (
          path.endsWith(`/agent-dms/${agOfflineReady}`) &&
          request.method === "PUT"
        ) {
          return globalThis.Response.json({
            id: chNewAgentDm,
            kind: "dm",
            dm_user_account_id: accAlex,
            dm_agent_id: agOfflineReady,
          });
        }
        return globalThis.Response.json({});
      },
    },
    { dom },
  );

  const { Discussions } = await vite.ssrLoadModule(
    "/src/pages/Discussions.tsx",
  );
  const { queryClient, revalidateSession } = await vite.ssrLoadModule(
    "/src/api/session.ts",
  );
  await revalidateSession();
  const { WorkBarSlots } = await vite.ssrLoadModule("/src/shell/WorkBar.tsx");
  const { WorkspaceProjection } = await vite.ssrLoadModule(
    "/src/shell/WorkspaceProjection.ts",
  );

  const orgA = {
    organization_id: oid,
    name: "OwlFoundry",
    role: "owner",
    suspended: false,
    workspaces: [
      {
        workspace_id: wid,
        name: "Studio",
        lifecycle: "active",
        effective_role: "admin",
        default_access: "write",
        is_default: true,
      },
      {
        workspace_id: wid2,
        name: "Platform",
        lifecycle: "active",
        effective_role: "admin",
        default_access: "write",
        is_default: false,
      },
    ],
  };

  let latestLocation;
  let goToDirectory;
  let switchWorkspace;

  function Harness() {
    const location = useLocation();
    latestLocation = location;
    goToDirectory = useNavigate();
    const [wsIndex, setWsIndex] = useState(0);
    switchWorkspace = setWsIndex;
    const [titleSlot, setTitleSlot] = useState(null);
    const [actionsSlot, setActionsSlot] = useState(null);
    const parts = location.pathname.split("/").filter(Boolean);
    const direct = parts[2] === "dms";
    const reference = parts[3];
    return h(
      "div",
      null,
      h("div", { ref: setTitleSlot, className: "test-title-slot" }),
      h("div", { ref: setActionsSlot, className: "test-actions-slot" }),
      h(
        WorkBarSlots.Provider,
        { value: { title: titleSlot, actions: actionsSlot } },
        h(
          WorkspaceProjection,
          {
            value: {
              people: {
                roster: [],
                members: [],
                agents: [],
                fleet: [],
                fleetPending: false,
                fleetError: null,
                rosterPending: false,
                rosterError: null,
                agentsReady: true,
                refetchRoster: async () => {},
                refetchFleet: async () => {},
              },
              channels: { data: [] },
              interruptedAt: 0,
            },
          },
          h(Discussions, {
            org: orgA,
            workspace: orgA.workspaces[wsIndex],
            tenancy: "multi_organization",
            direct,
            reference,
            account: accAlex,
          }),
        ),
      ),
    );
  }

  const findRowButton = (text) =>
    dom.findAll(
      dom.container,
      (el) =>
        el.tagName === "BUTTON" &&
        (el.getAttribute("class") ?? "").includes("directory-row") &&
        el.textContent.includes(text),
    )[0];

  const waitFor = async (check, label) => {
    const deadline = Date.now() + 5000;
    let ticks = 0;
    while (Date.now() < deadline) {
      const value = check();
      if (value) return value;
      ticks += 1;
      await act(async () => {
        if (ticks <= 4) await setImmediate();
        else await delay(10);
      });
    }
    throw new Error(`Timed out waiting for ${label}`);
  };

  try {
    await act(async () => {
      root.render(
        h(
          QueryClientProvider,
          { client: queryClient },
          h(
            MemoryRouter,
            { initialEntries: [`/${oid}/${wid}/channels/${chGeneral}`] },
            h(Harness),
          ),
        ),
      );
      await setImmediate();
    });

    // 1. Online-but-unverified Agent keeps a profile available without offering a DM.
    const badAgentRow = await waitFor(
      () => findRowButton("Unverified Online Bot"),
      "Unverified Online Bot row",
    );
    assert.equal(badAgentRow.disabled, false);
    assert.match(badAgentRow.textContent, /Online/);
    await act(() =>
      dom.reactProps(badAgentRow).onClick({ currentTarget: badAgentRow }),
    );
    assert.match(dom.container.textContent, /No active credential/);
    assert.doesNotMatch(dom.container.textContent, /Open DM/);
    await act(() =>
      dom.reactProps(badAgentRow).onClick({ currentTarget: badAgentRow }),
    );

    // 1b. Online attention-only local daemon with empty runtime stays clickable and never promises Ready.
    const noRuntimeRow = findRowButton("Local Daemon Bot");
    assert.ok(noRuntimeRow);
    assert.equal(noRuntimeRow.disabled, false);
    assert.match(noRuntimeRow.textContent, /No runtime reported/);

    assert.doesNotMatch(noRuntimeRow.textContent, /Ready|Can reply/);

    // 2. Clicking mobile Back from default channel #general navigates directly to the bare channel directory (does NOT bounce back to #general).
    const mobileBack = await waitFor(
      () =>
        dom.findAll(
          dom.container,
          (el) =>
            el.tagName === "BUTTON" &&
            el.getAttribute("aria-label") === "Back to Channels",
        )[0],
      "Back to Channels button",
    );
    await act(async () => {
      dom.reactProps(mobileBack).onClick();
      await setImmediate();
    });
    assert.equal(latestLocation.pathname, `/${oid}/${wid}/channels`);
    assert.match(dom.container.textContent, /All channels/);

    // 3. The DM directory remains a distinct entry. An existing DM opens without a PUT.
    await act(async () => goToDirectory(`/${oid}/${wid}/dms`));
    const meiRow = findRowButton("Mei Lin");
    assert.ok(meiRow);
    const putCountBeforeMei = requests.filter(
      (req) => req.method === "PUT",
    ).length;
    await openProfileDm(dom, meiRow);
    assert.equal(latestLocation.pathname, `/${oid}/${wid}/dms/${chExistingDm}`);
    assert.equal(
      requests.filter((req) => req.method === "PUT").length,
      putCountBeforeMei,
    );

    // 4. Online active Agent with dm_eligible=false has a descriptive profile but no DM action (0 PUT calls).
    const noReadRow = findRowButton("No Read Audit Bot");
    assert.ok(noReadRow);
    assert.equal(noReadRow.disabled, false);
    await act(() =>
      dom.reactProps(noReadRow).onClick({ currentTarget: noReadRow }),
    );
    assert.match(dom.container.textContent, /Direct messages unavailable/);
    assert.doesNotMatch(dom.container.textContent, /Open DM/);

    // 4b. Clicking offline-but-eligible Agent opens DM idempotently via PUT /agent-dms and NEVER auto-sends a message.
    const agentRow = findRowButton("Queued Build Bot");
    assert.ok(agentRow);
    assert.equal(agentRow.disabled, false);
    assert.match(agentRow.textContent, /Messages queue/);

    await openProfileDm(dom, agentRow);
    assert.equal(latestLocation.pathname, `/${oid}/${wid}/dms/${chNewAgentDm}`);
    assert.equal(
      requests.filter(
        (req) =>
          req.method === "PUT" &&
          req.path.endsWith(`/agent-dms/${agOfflineReady}`),
      ).length,
      1,
    );
    assert.equal(
      requests.filter(
        (req) => req.method === "POST" && req.path.endsWith("/messages"),
      ).length,
      0,
    );

    // 5. Failed PUT /human-dms surfaces an accessible inline alert without navigating away.
    failSamDm = true;
    const samRow = findRowButton("Sam Park");
    assert.ok(samRow);
    await openProfileDm(dom, samRow);
    assert.equal(latestLocation.pathname, `/${oid}/${wid}/dms/${chNewAgentDm}`);
    const profileAlerts = dom.findAll(
      dom.container,
      (el) => el.getAttribute("role") === "alert",
    );
    assert.ok(profileAlerts.length >= 1);
    failSamDm = false;
    await act(() => dom.reactProps(samRow).onClick({ currentTarget: samRow }));

    // 6. Workspace switch while PUT /human-dms is in flight fences the late response from navigating back.
    pendingSamDm = Promise.withResolvers();
    await openProfileDm(dom, findRowButton("Sam Park"));
    await act(async () => {
      switchWorkspace(1);
      await setImmediate();
    });
    await act(async () => {
      pendingSamDm.resolve();
      await setImmediate();
    });
    assert.notEqual(
      latestLocation.pathname,
      `/${oid}/${wid}/dms/${chNewHumanDm}`,
    );
    pendingSamDm = null;
  } finally {
    await act(() => root.unmount());
    queryClient.clear();
  }
});

test("An anchored profile moves up when its content grows and disconnects its observer on close", async (t) => {
  const dom = createTestDom();
  const people = { roster: [], agents: [], fleet: [] };
  let profile;
  let onResize;
  let disconnected = false;
  let height = 260;
  Object.assign(dom.window, {
    innerWidth: 1200,
    innerHeight: 720,
    ResizeObserver: class {
      constructor(callback) {
        onResize = callback;
      }
      observe(element) {
        profile = element;
        element.getBoundingClientRect = () => ({ width: 316, height });
      }
      disconnect() {
        disconnected = true;
      }
    },
  });
  dom.HTMLElement.prototype.showPopover = function () {
    this.getBoundingClientRect = () => ({ width: 316, height });
  };
  dom.HTMLElement.prototype.hidePopover = () => {};
  const { vite, root } = await lifecycleHarness(
    t,
    { HTMLElement: dom.HTMLElement },
    { dom },
  );
  const { ProfileProvider, useProfileTrigger } = await vite.ssrLoadModule(
    "/src/pages/discussions/ProfilePopover.tsx",
  );
  const client = new QueryClient({
    defaultOptions: { queries: { gcTime: Infinity } },
  });
  function Trigger() {
    return h(
      "button",
      useProfileTrigger({ kind: "human", id: accMei, name: "Mei Lin" }),
      "Open profile",
    );
  }
  try {
    await act(() =>
      root.render(
        h(
          QueryClientProvider,
          { client },
          h(
            MemoryRouter,
            null,
            h(
              ProfileProvider,
              {
                scope: { org: oid, workspace: wid },
                account: accAlex,
                dmsBase: "/dms",
                channels: [],
                people,
                desktop: true,
              },
              h(Trigger),
            ),
          ),
        ),
      ),
    );
    const button = dom.findAll(
      dom.container,
      (el) => el.tagName === "BUTTON",
    )[0];
    button.getBoundingClientRect = () => ({ left: 930, right: 1100, top: 640 });
    const toggle = () =>
      dom.reactProps(button).onClick({ currentTarget: button });
    await act(toggle);
    assert.equal(profile.style.left, "606px");
    assert.equal(profile.style.top, "448px");

    height = 416;
    onResize();
    assert.equal(profile.style.left, "606px");
    assert.equal(profile.style.top, "292px");
    await act(toggle);
    assert.equal(disconnected, true);
  } finally {
    await act(() => root.unmount());
    client.clear();
  }
});

test("Viewer in eligible Human DM keeps text composer active without Agent mentions or file attachments", async (t) => {
  const dom = createTestDom();
  dom.window.matchMedia = mockMatchMedia;
  const { vite, root } = await lifecycleHarness(
    t,
    { HTMLElement: dom.HTMLElement, matchMedia: mockMatchMedia },
    { dom },
  );
  const { Timeline } = await vite.ssrLoadModule(
    "/src/pages/discussions/Timeline.tsx",
  );
  const { WorkBarSlots } = await vite.ssrLoadModule("/src/shell/WorkBar.tsx");
  const topBar = dom.document.createElement("div");
  const { WorkspaceProjection } = await vite.ssrLoadModule(
    "/src/shell/WorkspaceProjection.ts",
  );
  const client = new QueryClient({
    defaultOptions: { queries: { gcTime: Infinity, retry: false } },
  });
  const scope = { org: oid, workspace: wid, channel: chExistingDm };
  client.setQueryData(
    workspaceKey({ org: oid, workspace: wid }, "channels", "history", {
      ownerId: chExistingDm,
      generation: 0,
      mode: "tail",
    }),
    {
      messages: [],
      has_earlier: false,
      has_more: false,
      requestedAt: globalThis.performance.now(),
    },
  );
  client.setQueryData(
    accountKey("capabilities", "discovery", { epoch: 0, authenticated: true }),
    { space_files_enabled: true },
  );

  const renderTimeline = (channel = {}, dmVisibility) =>
    act(() =>
      root.render(
        h(
          WorkBarSlots.Provider,
          { value: { actions: topBar } },
          h(
            QueryClientProvider,
            { client },
            h(
              MemoryRouter,
              null,
              h(
                WorkspaceProjection,
                {
                  value: {
                    people: {
                      roster: [],
                      members: [],
                      agents: [],
                      fleet: [],
                      fleetPending: false,
                      fleetError: null,
                      rosterPending: false,
                      rosterError: null,
                      agentsReady: true,
                      refetchRoster: async () => {},
                      refetchFleet: async () => {},
                    },
                    channels: { data: [] },
                    interruptedAt: 0,
                  },
                },
                h(Timeline, {
                  path: scope,
                  org: {
                    organization_id: oid,
                    name: "OwlFoundry",
                    role: "viewer",
                    suspended: false,
                    workspaces: [],
                  },
                  channel: {
                    id: chExistingDm,
                    kind: "human_dm",
                    human_low_account_id: accAlex,
                    human_high_account_id: accMei,
                    can_send: true,
                    instructions: "",
                    is_default: false,
                    revision: 1,
                    thread_epoch: 1,
                    topic: "",
                    created_at: "2026-12-27T00:00:00Z",
                    updated_at: "2026-12-27T00:00:00Z",
                    members: [],
                    agent_activities: [],
                    ...channel,
                  },
                  dmVisibility,
                  title: "Mei Lin",
                  people: {
                    roster: [
                      {
                        account_id: accMei,
                        display_name: "Mei Lin",
                        avatar_url: meiAvatar,
                        presence: "online",
                      },
                    ],
                    members: [],
                    agents: [],
                    fleet: [],
                    fleetPending: false,
                    fleetError: null,
                    rosterPending: false,
                    rosterError: null,
                    agentsReady: true,
                    refetchRoster: async () => {},
                    refetchFleet: async () => {},
                  },
                  account: accAlex,
                  workspace: "Studio",
                  workspaceWrite: false,
                  workspaceAdmin: false,
                  readOnly: false,
                  unread: false,
                  cardLink: (id) => `/${oid2}/${wid}/cards/${id}`,
                  onError: () => {},
                }),
              ),
            ),
          ),
        ),
      ),
    );

  try {
    await renderTimeline();
    const textareas = dom.findAll(
      dom.container,
      (el) => el.tagName === "TEXTAREA",
    );
    assert.equal(textareas.length, 1);
    assert.equal(textareas[0].disabled, false);
    // Viewer has no file attachment trigger in composer.
    const fileButtons = dom.findAll(
      dom.container,
      (el) =>
        el.tagName === "BUTTON" &&
        (el.getAttribute("aria-label") ?? "").includes("Attach"),
    );
    assert.equal(fileButtons.length, 0);

    await t.test(
      "Removed Agent DM history has no visibility actions",
      async () => {
        const readOnlyAgentDm = {
          kind: "dm",
          dm_agent_id: agReady,
          dm_user_account_id: accAlex,
          dm_agent_name: "Retired Agent",
          can_send: false,
        };
        const visibility = { hidden: false, throughSeq: 7, returnTo: "/dms" };
        await renderTimeline(readOnlyAgentDm, visibility);
        assert.match(topBar.textContent, /Hide DM with Retired Agent/);

        await renderTimeline(
          { ...readOnlyAgentDm, dm_agent_removed: true },
          visibility,
        );
        assert.doesNotMatch(topBar.textContent, /Hide DM|Show in sidebar/);
        assert.equal(
          dom.findAll(
            topBar,
            (el) => el.getAttribute("aria-label") === "More actions",
          ).length,
          0,
        );
      },
    );
  } finally {
    await act(() => root.unmount());
    client.clear();
  }
});

test("Same-workspace route switch invalidates in-flight DM PUT on both delayed success and delayed error without hijacking drafts", async (t) => {
  const dom = createTestDom();
  dom.window.matchMedia = () => ({ ...mockMatchMedia(), matches: false });
  let pendingSam = null;
  let failSam = false;

  const { vite, root } = await lifecycleHarness(
    t,
    {
      HTMLElement: dom.HTMLElement,
      fetch: async (request) => {
        const path = new globalThis.URL(request.url).pathname;
        if (path.endsWith("/auth/session")) {
          return globalThis.Response.json({
            account_id: accAlex,
            display_name: "Alex Chen",
            avatar_url: alexAvatar,
            csrf_token: "csrf-token",
            organizations: [],
          });
        }
        if (path.endsWith("/channels") && request.method === "GET") {
          return globalThis.Response.json([
            {
              id: chGeneral,
              kind: "public",
              name: "general",
              is_default: true,
              has_unread: false,
              has_unread_mention: false,
            },
            {
              id: chExistingDm,
              kind: "human_dm",
              human_low_account_id: accAlex,
              human_high_account_id: accMei,
              is_default: false,
              can_send: true,
              has_unread: false,
              has_unread_mention: false,
            },
          ]);
        }
        const msgMatch = /\/channels\/([^/]+)\/messages$/.exec(path);
        if (msgMatch && request.method === "GET") {
          return globalThis.Response.json({
            messages: [],
            has_earlier: false,
            has_more: false,
          });
        }
        if (path.endsWith(`/channels/${chGeneral}`)) {
          return globalThis.Response.json({
            id: chGeneral,
            kind: "public",
            name: "general",
            topic: "",
            instructions: "",
            is_default: true,
            posting_policy: "all_members",
            revision: 1,
            thread_epoch: 1,
            created_at: "2026-12-27T00:00:00Z",
            updated_at: "2026-12-27T00:00:00Z",
            members: [],
            agent_activities: [],
          });
        }
        if (path.endsWith(`/channels/${chExistingDm}`)) {
          return globalThis.Response.json({
            id: chExistingDm,
            kind: "human_dm",
            human_low_account_id: accAlex,
            human_high_account_id: accMei,
            can_send: true,
            topic: "",
            instructions: "",
            is_default: false,
            revision: 1,
            thread_epoch: 1,
            created_at: "2026-12-27T00:00:00Z",
            updated_at: "2026-12-27T00:00:00Z",
            members: [],
            agent_activities: [],
          });
        }
        if (path.endsWith("/members")) {
          return globalThis.Response.json({
            members: [
              {
                account_id: accAlex,
                display_name: "Alex Chen",
                avatar_url: alexAvatar,
                presence: "online",
              },
              {
                account_id: accMei,
                display_name: "Mei Lin",
                avatar_url: meiAvatar,
                presence: "online",
              },
              {
                account_id: accSam,
                display_name: "Sam Park",
                avatar_url: null,
                presence: "offline",
              },
            ],
            next_cursor: null,
          });
        }
        if (path.endsWith("/agents")) return globalThis.Response.json([]);
        if (path.endsWith(`/human-dms/${accSam}`) && request.method === "PUT") {
          await pendingSam.promise;
          if (failSam) {
            return new globalThis.Response("Service Unavailable", {
              status: 503,
            });
          }
          return globalThis.Response.json({
            id: chNewHumanDm,
            kind: "human_dm",
            human_low_account_id: accAlex,
            human_high_account_id: accSam,
          });
        }
        return globalThis.Response.json({});
      },
    },
    { dom },
  );

  const { Discussions } = await vite.ssrLoadModule(
    "/src/pages/Discussions.tsx",
  );
  const { queryClient } = await vite.ssrLoadModule("/src/api/session.ts");
  const { WorkspaceProjection } = await vite.ssrLoadModule(
    "/src/shell/WorkspaceProjection.ts",
  );

  const orgA = {
    organization_id: oid,
    name: "OwlFoundry",
    role: "owner",
    suspended: false,
    workspaces: [
      {
        workspace_id: wid,
        name: "Studio",
        lifecycle: "active",
        effective_role: "admin",
        default_access: "write",
        is_default: true,
      },
    ],
  };

  let latestPath = "";
  let goTo;
  function Harness() {
    const location = useLocation();
    const navigate = useNavigate();
    latestPath = location.pathname;
    goTo = navigate;
    const parts = location.pathname.split("/").filter(Boolean);
    return h(
      WorkspaceProjection,
      {
        value: {
          people: {
            roster: [],
            members: [],
            agents: [],
            fleet: [],
            fleetPending: false,
            fleetError: null,
            rosterPending: false,
            rosterError: null,
            agentsReady: true,
            refetchRoster: async () => {},
            refetchFleet: async () => {},
          },
          channels: { data: [] },
          interruptedAt: 0,
        },
      },
      h(Discussions, {
        org: orgA,
        workspace: orgA.workspaces[0],
        tenancy: "multi_organization",
        direct: parts[2] === "dms",
        reference: parts[3],
        account: accAlex,
      }),
    );
  }

  const findRowButton = (text) =>
    dom.findAll(
      dom.container,
      (el) =>
        el.tagName === "BUTTON" &&
        (el.getAttribute("class") ?? "").includes("directory-row") &&
        el.textContent.includes(text),
    )[0];

  const waitFor = async (check, label) => {
    const deadline = Date.now() + 5000;
    let ticks = 0;
    while (Date.now() < deadline) {
      const value = check();
      if (value) return value;
      ticks += 1;
      await act(async () => {
        if (ticks <= 4) await setImmediate();
        else await delay(10);
      });
    }
    throw new Error(`Timed out waiting for ${label}`);
  };

  try {
    await act(async () => {
      root.render(
        h(
          QueryClientProvider,
          { client: queryClient },
          h(
            MemoryRouter,
            { initialEntries: [`/${oid}/${wid}/channels/${chGeneral}`] },
            h(Harness),
          ),
        ),
      );
      await setImmediate();
    });

    // 1. Start PUT for Sam from #general, then switch in the SAME workspace to Mei's DM and enter a draft.
    pendingSam = Promise.withResolvers();
    const samBtn = await waitFor(() => findRowButton("Sam Park"), "Sam Park");
    await openProfileDm(dom, samBtn);
    await act(async () => {
      goTo(`/${oid}/${wid}/dms/${chExistingDm}`);
      await setImmediate();
    });
    const composer = await waitFor(
      () => dom.findAll(dom.container, (el) => el.tagName === "TEXTAREA")[0],
      "Mei DM composer",
    );
    await act(async () => {
      dom.reactProps(composer).onChange({
        currentTarget: { value: "Unsent draft in Mei DM" },
      });
      await setImmediate();
    });

    // Delayed PUT success for Sam MUST NOT navigate away from Mei DM or discard the draft.
    await act(async () => {
      pendingSam.resolve();
      await setImmediate();
      await setImmediate();
    });
    assert.equal(latestPath, `/${oid}/${wid}/dms/${chExistingDm}`);
    assert.equal(
      dom.reactProps(
        dom.findAll(dom.container, (el) => el.tagName === "TEXTAREA")[0],
      ).value,
      "Unsent draft in Mei DM",
    );

    // 2. Start PUT for Sam again from Mei DM, switch back to #general, and let Sam's PUT fail with 503:
    // delayed failure MUST NOT leak an alert into #general!
    failSam = true;
    pendingSam = Promise.withResolvers();
    await openProfileDm(dom, findRowButton("Sam Park"));
    await act(async () => {
      goTo(`/${oid}/${wid}/channels/${chGeneral}`);
      await setImmediate();
    });
    await act(async () => {
      pendingSam.resolve();
      await setImmediate();
      await setImmediate();
    });
    assert.equal(latestPath, `/${oid}/${wid}/channels/${chGeneral}`);
    assert.equal(
      dom.findAll(dom.container, (el) =>
        (el.getAttribute("class") ?? "").includes("discussion-profile"),
      ).length,
      0,
    );
  } finally {
    await act(() => root.unmount());
    queryClient.clear();
  }
});

test("ConversationDirectory keeps active filter clearable when totalCount drops below 8, and mobile /dms?new=1 keeps directory drawer open after stripping query", async (t) => {
  const dom = createTestDom();
  // Simulate mobile viewport (< 1024px)
  dom.window.matchMedia = () => ({
    matches: false,
    media: "",
    addEventListener() {},
    removeEventListener() {},
  });
  const { vite, root } = await lifecycleHarness(
    t,
    { HTMLElement: dom.HTMLElement },
    { dom },
  );
  const { ConversationDirectory } = await vite.ssrLoadModule(
    "/src/pages/discussions/ConversationDirectory.tsx",
  );
  const { Discussions } = await vite.ssrLoadModule(
    "/src/pages/Discussions.tsx",
  );
  const { queryClient } = await vite.ssrLoadModule("/src/api/session.ts");

  const makeRoster = (count) =>
    Array.from({ length: count }, (_, idx) => ({
      account_id: `0194f320-0003-7000-8000-0000000000${String(idx + 1).padStart(2, "0")}`,
      display_name: idx === 0 ? "Mei Lin" : `Member ${idx + 1}`,
      avatar_url: null,
      presence: "online",
    }));

  let setCount;
  function FilterHost() {
    const [count, updateCount] = useState(8);
    setCount = updateCount;
    return h(
      MemoryRouter,
      { initialEntries: [`/${oid}/${wid}/dms`] },
      h(ConversationDirectory, {
        scope: { org: oid, workspace: wid },
        account: accAlex,
        dmsBase: `/${oid}/${wid}/dms`,
        selectedChannelId: undefined,
        channels: [],
        people: {
          roster: makeRoster(count),
          members: [],
          agents: [],
          fleet: [],
          fleetPending: false,
          fleetError: null,
          rosterPending: false,
          rosterError: null,
          agentsReady: true,
          refetchRoster: async () => {},
          refetchFleet: async () => {},
        },
        readOnly: false,
        isViewer: false,
      }),
    );
  }

  try {
    await act(() => root.render(h(FilterHost)));
    const searchInput = () =>
      dom.findAll(
        dom.container,
        (el) =>
          el.tagName === "INPUT" &&
          (el.type === "search" || el.getAttribute("type") === "search"),
      )[0];
    assert.ok(searchInput(), "filter input shows at 8 entries");

    await act(() =>
      dom.reactProps(searchInput()).onChange({
        currentTarget: { value: "Mei" },
      }),
    );
    assert.equal(
      dom.findAll(dom.container, (el) =>
        (el.getAttribute("class") ?? "").includes("directory-row"),
      ).length,
      1,
    );

    // Drop totalCount from 8 -> 7: search input MUST remain visible so the user can clear it!
    await act(() => setCount(7));
    assert.ok(
      searchInput(),
      "active filter input stays visible when totalCount drops below 8",
    );
    assert.equal(dom.reactProps(searchInput()).value, "Mei");

    // Clearing the filter restores all 7 rows and hides the search box cleanly.
    await act(() =>
      dom.reactProps(searchInput()).onChange({
        currentTarget: { value: "" },
      }),
    );
    assert.equal(searchInput(), undefined);
    assert.equal(
      dom.findAll(dom.container, (el) =>
        (el.getAttribute("class") ?? "").includes("directory-row"),
      ).length,
      7,
    );

    // Part 2: Mobile /dms?new=1 strips ?new=1 via replace WITHOUT closing the mobile directory drawer!
    let loc;
    function MobileNewHost() {
      loc = useLocation();
      return h(Discussions, {
        org: {
          organization_id: oid,
          name: "OwlFoundry",
          role: "owner",
          suspended: false,
          workspaces: [],
        },
        workspace: {
          workspace_id: wid,
          name: "Studio",
          lifecycle: "active",
          effective_role: "admin",
          default_access: "write",
          is_default: true,
        },
        tenancy: "multi_organization",
        direct: true,
        reference: undefined,
        account: accAlex,
      });
    }
    queryClient.setQueryData(
      workspaceKey({ org: oid, workspace: wid }, "channels", "list"),
      [],
    );
    await act(async () => {
      root.render(
        h(
          QueryClientProvider,
          { client: queryClient },
          h(
            MemoryRouter,
            { initialEntries: [`/${oid}/${wid}/dms?new=1`] },
            h(MobileNewHost),
          ),
        ),
      );
      await setImmediate();
      await setImmediate();
    });
    assert.equal(loc.search, "");
    const mobileDialogs = dom.findAll(
      dom.container,
      (el) =>
        el.tagName === "DIALOG" &&
        el.getAttribute("data-dialog-kind") === "conversation-directory",
    );
    assert.equal(
      mobileDialogs.length,
      1,
      "mobile directory drawer must remain open after stripping ?new=1",
    );
  } finally {
    await act(() => root.unmount());
    queryClient.clear();
  }
});
