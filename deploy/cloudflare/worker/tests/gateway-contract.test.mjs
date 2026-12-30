import assert from "node:assert/strict";
import { once } from "node:events";
import { TextDecoderStream } from "node:stream/web";
import { test } from "node:test";
import { URLSearchParams } from "node:url";
import WebSocket from "ws";
import {
  bearer,
  secret,
  workspace,
  memberId,
  taggedId,
  machinePath,
  machineHeaders,
  browserPath,
  browserHeaders,
  deadlineMs,
  until,
  hold,
  coreFixture,
  gateway,
  rejectSocket,
  connect,
} from "./gateway-fixture.mjs";

function command(
  address,
  action,
  input,
  authorization = bearer,
  signal = AbortSignal.timeout(deadlineMs),
) {
  return fetch(`${address}/internal/ws/${action}`, {
    method: "POST",
    headers: { authorization, "content-type": "application/json" },
    body: JSON.stringify(input),
    signal,
  });
}

function machinePush(carrier) {
  return {
    kind: "machine",
    workspace_id: workspace,
    machine_id: carrier.machine_id,
    epoch: carrier.epoch,
    frame: { type: "bindings_changed", binding_version: 7 },
  };
}

async function result(response, status, body) {
  assert.equal(response.status, status);
  if (body !== undefined) assert.deepEqual(await response.json(), body);
  else await response.body?.cancel();
}

async function newestOpen(core, kind) {
  return until(
    () =>
      core.events.findLast(
        (item) => item.event.type === "ws_open" && item.carrier.kind === kind,
      )?.carrier,
    `Core ${kind} open event`,
  );
}

async function waitPush(privateAddress, input, count) {
  await until(async (signal) => {
    const response = await command(
      privateAddress,
      "push",
      input,
      bearer,
      signal,
    );
    if (response.status === 503) {
      await response.body?.cancel();
      return false;
    }
    await result(response, 200, { delivered: count });
    return true;
  }, "an open carrier");
}

for (const mode of ["rust", "wrangler"]) {
  test(
    `shared Gateway transport contract (${mode})`,
    { timeout: 45_000 },
    async (t) => {
      const core = await coreFixture(t);
      const { state } = core;
      const { address, privateAddress } = await gateway(t, mode, core);
      await result(await command(address, "push", {}, bearer), 404);
      await result(
        await command(privateAddress, "push", {}, "Bearer wrong"),
        401,
      );
      await rejectSocket(
        address,
        browserPath.replace(workspace, "not-a-uuid"),
        browserHeaders(memberId),
        400,
      );
      await rejectSocket(
        address,
        machinePath("first").replace(workspace, "not-a-uuid"),
        machineHeaders,
        400,
      );
      await result(
        await command(privateAddress, "push", {
          kind: "browser",
          workspace_id: "not-a-uuid",
          member_ids: [memberId],
          epochs: [1],
          hint: { scope: "workspace" },
        }),
        400,
      );
      await rejectSocket(
        address,
        browserPath,
        browserHeaders(memberId, "https://other.test"),
        403,
      );
      await rejectSocket(
        address,
        browserPath,
        browserHeaders("unrecognized"),
        401,
      );
      await rejectSocket(
        address,
        machinePath("first"),
        { authorization: "Bearer wrong" },
        401,
      );
      await rejectSocket(
        address,
        machinePath("first").replace(
          workspace,
          "57000000-0000-4000-8000-000000000bad",
        ),
        machineHeaders,
        403,
      );

      const pending = hold();
      state.holdOpen = pending;
      const first = await connect(
        t,
        address,
        machinePath("first").replace(workspace, workspace.toUpperCase()),
        machineHeaders,
      );
      const firstCarrier = await newestOpen(state, "machine");
      assert.equal(first.upgrade.statusCode, 101);
      assert.equal(
        first.upgrade.headers["x-owlspace-carrier-epoch"],
        String(firstCarrier.epoch),
      );
      await result(
        await command(privateAddress, "push", machinePush(firstCarrier)),
        503,
        { reason: "pending_open" },
      );
      const firstFrame = hold();
      state.holdFrame = firstFrame;
      const ack = (binding_version) =>
        JSON.stringify({ type: "binding_ack", binding_version });
      const seenAck = (version) =>
        state.events.find(
          (item) => item.event.frame?.binding_version === version,
        );
      await new Promise((resolve, reject) => {
        first.socket.send(ack(7), (error) =>
          error ? reject(error) : resolve(),
        );
      });
      if (mode === "wrangler") {
        await until(
          () => first.inbox.shift() === "fixture:ack-7-entered",
          "pre-open ACK entered the Wrangler Hub",
        );
      } else {
        // Rust waits for open confirmation before polling the WebSocket. This
        // ping, sent after the ACK on the same socket, is answered after release.
        first.socket.send("ping");
      }
      await result(
        await command(privateAddress, "push", machinePush(firstCarrier)),
        503,
        { reason: "pending_open" },
      );
      assert.equal(
        seenAck(7),
        undefined,
        "hold frame until Core confirms open",
      );
      pending.release();
      if (mode === "rust") {
        await until(
          () => first.inbox.shift() === "pong",
          "queued pre-open ping",
        );
      }
      await waitPush(privateAddress, machinePush(firstCarrier), 1);
      await until(() => first.inbox.length === 1, "first binding change");
      assert.deepEqual(
        JSON.parse(first.inbox.shift()),
        machinePush(firstCarrier).frame,
      );
      const accepted = await until(() => seenAck(7), "forwarded pre-open ACK");
      assert.deepEqual(accepted, {
        carrier: firstCarrier,
        event: {
          type: "machine_frame",
          frame: { type: "binding_ack", binding_version: 7 },
        },
      });
      assert.deepEqual(
        state.prematureFrames,
        [],
        "no ACK reaches Core before open confirmation",
      );
      const traffic = state.events.length;
      first.socket.send("ping");
      await until(() => first.inbox.shift() === "pong", "local text keepalive");
      assert.equal(state.events.length, traffic);
      first.socket.send(ack(8));
      first.socket.send(ack(9));
      first.socket.send("ping");
      await until(
        () => first.inbox.shift() === "pong",
        "ping during ACK burst",
      );
      firstFrame.release();
      await until(
        () => seenAck(8) && seenAck(9),
        "both ACKs behind in-flight ACK",
      );
      assert.equal(first.socket.readyState, WebSocket.OPEN);

      for (const [purpose, anchors, response] of [
        [
          "work",
          {
            card_id: "57000000-0000-4000-8000-000000000001",
            board_id: "57000000-0000-4000-8000-000000000002",
          },
          { type: "receipt" },
        ],
        [
          "attention",
          {
            channel_id: "57000000-0000-4000-8000-000000000003",
            thread_epoch: 2,
          },
          { type: "not_accepted", reason: "capacity" },
        ],
        ...["folders_unavailable", "multi_root_unsupported"].map((reason) => [
          "work",
          {
            card_id: "57000000-0000-4000-8000-000000000001",
            board_id: "57000000-0000-4000-8000-000000000002",
          },
          { type: "not_accepted", reason },
        ]),
        [
          "attention",
          {
            channel_id: "57000000-0000-4000-8000-000000000004",
            thread_epoch: 3,
          },
          {
            type: "not_accepted",
            reason: "deferred",
            blocker_delivery_id: "57000000-0000-4000-8000-000000000005",
            blocker_claim_generation: "57000000-0000-4000-8000-000000000006",
          },
        ],
      ]) {
        const multi = [
          "folders_unavailable",
          "multi_root_unsupported",
        ].includes(response.reason);
        const local =
          multi ||
          response.type === "receipt" ||
          response.reason === "deferred";
        const frame = {
          type: "wakeup",
          wire_version: 3,
          delivery_id: "57000000-0000-4000-8000-000000000007",
          attempt_generation: 4,
          workspace_id: firstCarrier.workspace_id,
          machine_id: firstCarrier.machine_id,
          target_agent_id: "57000000-0000-4000-8000-000000000010",
          purpose,
          claim_by: "2027-01-01T00:00:00Z",
          folders_revision: local ? 15 : 0,
          folder_keys: multi ? ["a".repeat(64), "b".repeat(64)] : [],
          route: { mode: local ? "local" : "managed" },
          ...anchors,
        };
        await result(
          await command(privateAddress, "push", {
            ...machinePush(firstCarrier),
            frame,
          }),
          200,
          { delivered: 1 },
        );
        assert.deepEqual(
          JSON.parse(await until(() => first.inbox.shift(), "wakeup offer")),
          frame,
        );
        const inbound = {
          ...response,
          delivery_id: frame.delivery_id,
          attempt_generation: frame.attempt_generation,
          ...(response.type === "not_accepted" && {
            folders_revision: frame.folders_revision,
          }),
        };
        const before = state.events.length;
        first.socket.send(JSON.stringify(inbound));
        assert.deepEqual(
          await until(() => state.events[before], `forwarded ${inbound.type}`),
          {
            carrier: firstCarrier,
            event: { type: "machine_frame", frame: inbound },
          },
        );
      }

      const before = state.events.length;
      for (const malformed of [
        "{",
        "null",
        "[]",
        JSON.stringify({}),
        JSON.stringify({ type: 1 }),
        JSON.stringify({ type: "receipt" }),
        JSON.stringify({ type: "receipt", delivery_id: "not-a-uuid" }),
      ]) {
        first.socket.send(malformed);
      }
      const id = "57000000-0000-4000-8000-000000000007";
      const deferredWithoutBlocker = {
        type: "not_accepted",
        delivery_id: id,
        reason: "deferred",
      };
      first.socket.send(JSON.stringify(deferredWithoutBlocker));
      assert.deepEqual(
        await until(
          () => state.events[before],
          "transport accepts malformed business fields",
        ),
        {
          carrier: firstCarrier,
          event: { type: "machine_frame", frame: deferredWithoutBlocker },
        },
      );
      const raw = `{"type":"future_frame","delivery_id":"${id.replaceAll("-", "")}","folders_revision":9223372036854775807,"extension":{"ok":true}}`;
      first.socket.send(raw);
      const forwarded = await until(
        () => state.eventJson[before + 1],
        "forwarded raw frame",
      );
      assert.ok(forwarded.includes(`"frame":${raw}`), forwarded);

      const reconnect = await connect(
        t,
        address,
        machinePath("second"),
        machineHeaders,
      );
      const secondCarrier = await until(() => {
        const carrier = state.events.findLast(
          (item) =>
            item.event.type === "ws_open" && item.carrier.kind === "machine",
        )?.carrier;
        return carrier?.epoch > firstCarrier.epoch ? carrier : false;
      }, "replacement carrier registration");
      assert.equal(secondCarrier.epoch, firstCarrier.epoch + 1);
      assert.equal(reconnect.upgrade.statusCode, 101);
      assert.equal(
        reconnect.upgrade.headers["x-owlspace-carrier-epoch"],
        String(secondCarrier.epoch),
      );
      await waitPush(privateAddress, machinePush(secondCarrier), 1);
      await result(
        await command(privateAddress, "push", machinePush(firstCarrier)),
        410,
        { reason: "epoch_mismatch" },
      );
      const closed = once(first.socket, "close");
      await result(await command(privateAddress, "kick", firstCarrier), 200, {
        delivered: 1,
      });
      await closed;
      await result(await command(privateAddress, "kick", firstCarrier), 200, {
        delivered: 0,
      });
      assert.equal(reconnect.socket.readyState, WebSocket.OPEN);
      await until(
        () =>
          state.events.some(
            (item) =>
              item.carrier.epoch === firstCarrier.epoch &&
              item.event.type === "ws_closed",
          ),
        "recorded close",
      );

      const race = hold();
      state.holdOpen = race;
      const revoked = await connect(
        t,
        address,
        machinePath("pending-revocation"),
        machineHeaders,
      );
      const pendingCarrier = await until(() => {
        const carrier = state.events.findLast(
          (item) =>
            item.event.type === "ws_open" && item.carrier.kind === "machine",
        )?.carrier;
        return carrier?.epoch > secondCarrier.epoch ? carrier : false;
      }, "pending revocation registration");
      await result(
        await command(privateAddress, "push", machinePush(pendingCarrier)),
        503,
        { reason: "pending_open" },
      );
      const revokedClose = once(revoked.socket, "close");
      await result(await command(privateAddress, "kick", pendingCarrier), 200, {
        delivered: 1,
      });
      race.release(); // Even a winning Core response must not reinstall a socket the edge just kicked.
      await revokedClose;
      await result(
        await command(privateAddress, "push", machinePush(pendingCarrier)),
        410,
        { reason: "epoch_mismatch" },
      );
      await waitPush(privateAddress, machinePush(secondCarrier), 1);

      const browser = await connect(
        t,
        address,
        browserPath.replace(workspace, workspace.toUpperCase()),
        browserHeaders(memberId),
      );
      const browserCarrier = await newestOpen(state, "browser");
      const tagged = await connect(
        t,
        address,
        browserPath,
        browserHeaders(taggedId),
      );
      const taggedCarrier = await until(
        () =>
          state.events.find(
            (item) =>
              item.event.type === "ws_open" &&
              item.carrier.principal_id === taggedId,
          )?.carrier,
        "tagged account registration",
      );
      const hint = { scope: "workspace", seq: 42 };
      await waitPush(
        privateAddress,
        {
          kind: "browser",
          workspace_id: workspace,
          member_ids: [taggedId],
          epochs: [taggedCarrier.epoch],
          hint,
        },
        1,
      );
      await until(
        () => tagged.inbox.length === 1,
        "tagged account invalidation",
      );
      assert.deepEqual(JSON.parse(tagged.inbox.shift()), hint);
      assert.deepEqual(browser.inbox, []);
      const inboxHint = {
        kind: "browser",
        workspace_id: workspace,
        member_ids: [taggedId],
        hint: { scope: "inbox" },
      };
      await result(await command(privateAddress, "push", inboxHint), 400);
      await result(
        await command(privateAddress, "push", {
          ...inboxHint,
          epochs: [browserCarrier.epoch],
        }),
        410,
        { reason: "not_connected" },
      );
      await result(
        await command(privateAddress, "push", {
          ...inboxHint,
          epochs: [taggedCarrier.epoch],
          hint: { ...inboxHint.hint, seq: 42 },
        }),
        400,
      );
      await waitPush(
        privateAddress,
        { ...inboxHint, epochs: [taggedCarrier.epoch] },
        1,
      );
      await until(
        () => tagged.inbox.length === 1,
        "private Inbox invalidation",
      );
      assert.deepEqual(JSON.parse(tagged.inbox.shift()), { scope: "inbox" });
      assert.deepEqual(browser.inbox, []);
      const beforeBrowserFrame = state.requests.length;
      browser.socket.send(
        JSON.stringify({ type: "binding_ack", binding_version: 123 }),
      );
      browser.socket.send("ping");
      await until(
        () => browser.inbox.shift() === "pong",
        "Browser local keepalive",
      );
      assert.deepEqual(state.requests.slice(beforeBrowserFrame), []);
      const taggedClosed = once(tagged.socket, "close");
      await result(await command(privateAddress, "kick", taggedCarrier), 200, {
        delivered: 1,
      });
      await taggedClosed;
      assert.equal(browserCarrier.principal_id, memberId);
      await waitPush(
        privateAddress,
        {
          kind: "browser",
          workspace_id: workspace.toUpperCase(),
          member_ids: [memberId],
          epochs: [browserCarrier.epoch],
          hint,
        },
        1,
      );
      await until(
        () => browser.inbox.length === 1,
        "local Member invalidation",
      );
      assert.deepEqual(JSON.parse(browser.inbox.shift()), hint);

      const secondTab = await connect(
        t,
        address,
        browserPath,
        browserHeaders(memberId),
      );
      const secondTabCarrier = await until(
        () =>
          state.events.find(
            (item) =>
              item.event.type === "ws_open" &&
              item.carrier.principal_id === memberId &&
              item.carrier.epoch > browserCarrier.epoch,
          )?.carrier,
        "second local Member carrier",
      );
      const targeted = {
        kind: "browser",
        workspace_id: workspace,
        member_ids: [memberId],
        epochs: [secondTabCarrier.epoch],
        hint,
      };
      await waitPush(privateAddress, targeted, 1);
      await until(
        () => secondTab.inbox.length > 0,
        "epoch-scoped Member invalidation",
      );
      assert.deepEqual(JSON.parse(secondTab.inbox.shift()), hint);
      browser.socket.send("ping");
      await until(
        () => browser.inbox.includes("pong"),
        "excluded carrier still connected",
      );
      assert.deepEqual(browser.inbox, ["pong"]);
      for (const epochs of [undefined, null, [], ["1"]]) {
        await result(
          await command(privateAddress, "push", { ...targeted, epochs }),
          400,
        );
      }

      for (const path of [
        "/api/oauth/token",
        "/app/manifest.webmanifest",
        "/extension/tokens?x=a%2Fb",
      ]) {
        await result(await fetch(`${address}${path}`), 200, { path });
      }
      const discovery = await fetch(
        `${address}/.well-known/oauth-protected-resource/api/mcp`,
      );
      assert.equal(discovery.headers.get("mcp-protocol-version"), "2025-11-25");
      for (const endpoint of ["register", "token", "revoke"]) {
        const path = `/api/oauth/${endpoint}`;
        const body = new URLSearchParams({ client_id: "proxy-contract" });
        const oauth = await fetch(`${address}${path}`, {
          method: "POST",
          body,
        });
        assert.equal(oauth.headers.get("cache-control"), "no-store");
        await result(oauth, 200, {
          path,
          method: "POST",
          form: body.toString(),
          contentType: "application/x-www-form-urlencoded;charset=UTF-8",
        });
      }
      for (const method of ["GET", "DELETE"]) {
        const response = await fetch(`${address}/api/mcp`, { method });
        assert.equal(response.status, 405);
        assert.equal(response.headers.get("allow"), "POST");
      }
      const consent = await fetch(`${address}/app/oauth/authorize`, {
        redirect: "manual",
      });
      await result(consent, 302);
      assert.equal(consent.headers.get("location"), "/app/signin");
      await result(await fetch(`${address}/x/%2e%2e/internal/jobs/tick`), 404);

      const streaming = hold();
      state.holdSse = streaming;
      try {
        const response = await fetch(`${address}/api/mcp`, {
          method: "POST",
          body: "first",
          signal: AbortSignal.timeout(7_000),
          headers: {
            authorization: "Bearer mcp-user",
            "MCP-Protocol-Version": "2026-07-28",
            "Mcp-Method": "tools/call",
            "Mcp-Name": "list",
            "Mcp-Param-Workspace": "one",
            "X-OwlSpace-Internal-Gateway": "untrusted",
            "X-OwlSpace-Internal-Public-Host": "forged.example",
            "X-OwlSpace-Internal-Proxy-Proof": "forged-proof",
            Forwarded: "host=forged.example",
            "X-Forwarded-Host": "forged.example",
            "X-OwlSpace-Next-Wake-At": "fake",
          },
        });
        assert.equal(response.headers.get("content-type"), "text/event-stream");
        assert.equal(
          response.headers.get("cache-control"),
          "private, no-store",
        );
        assert.equal(response.headers.get("x-owlspace-next-wake-at"), null);
        const events = sseFrames(response.body);
        assert.deepEqual(await events.next(), {
          value: "data: first",
          done: false,
        });
        const proxied = state.requests.findLast(
          (req) => req.path === "/api/mcp",
        ).headers;
        for (const [header, value] of Object.entries({
          authorization: "Bearer mcp-user",
          "mcp-protocol-version": "2026-07-28",
          "mcp-method": "tools/call",
          "mcp-name": "list",
          "mcp-param-workspace": "one",
        }))
          assert.equal(proxied[header], value);
        assert.equal(proxied["x-owlspace-internal-gateway"], undefined);
        assert.equal(
          proxied["x-owlspace-internal-public-host"],
          new URL(address).host,
        );
        assert.equal(proxied["x-owlspace-internal-proxy-proof"], secret);
        assert.equal(proxied.forwarded, undefined);
        assert.equal(proxied["x-forwarded-host"], undefined);
        assert.equal(proxied["x-owlspace-next-wake-at"], undefined);
        streaming.release();
        assert.deepEqual(await events.next(), {
          value: "data: end",
          done: false,
        });
        assert.equal((await events.next()).done, true);
      } finally {
        streaming.release();
      }

      state.hint = new Date(Date.now() + 120_000).toISOString();
      const mutation = await fetch(`${address}/api/deadline`, {
        method: "POST",
      });
      assert.equal(mutation.headers.get("x-owlspace-next-wake-at"), null);
      await result(mutation, 200);
      if (mode === "wrangler") await schedulerContract(address, state);
    },
  );
}

async function* sseFrames(stream) {
  let pending = "";
  for await (const chunk of stream.pipeThrough(new TextDecoderStream())) {
    pending += chunk;
    let end;
    while ((end = pending.indexOf("\n\n")) !== -1) {
      yield pending.slice(0, end);
      pending = pending.slice(end + 2);
    }
  }
  assert.equal(pending, "", "SSE stream ended between frame delimiters");
}

async function schedulerContract(address, state) {
  const alarm = async (signal = AbortSignal.timeout(deadlineMs)) =>
    (await fetch(`${address}/__fixture/alarm`, { signal })).json();
  const set = (at) =>
    fetch(`${address}/__fixture/alarm?at=${at}`, { method: "POST" });
  await until(
    async (signal) => (await alarm(signal)) === Date.parse(state.hint),
    "hint-driven alarm",
  );
  const tick = hold();
  state.holdTick = tick;
  try {
    await result(await set(Date.now() + 50), 204);
    await until(() => state.ticks === 1, "scheduled Core tick");
    const earlier = Date.now() + 120_000;
    await Promise.all([
      set(earlier + 30_000),
      set(earlier),
      set(earlier + 60_000),
    ]).then((responses) =>
      Promise.all(responses.map((response) => result(response, 204))),
    );
    tick.release();
    await until(
      async (signal) => (await alarm(signal)) === earlier,
      "the in-flight tick preserves its concurrent earlier hint",
    );
    const schedule = async () => {
      await result(
        await fetch(`${address}/__scheduled?cron=0%20*/6%20*%20*%20*`),
        200,
      );
    };
    const maintain = async (next, count, expectedWake) => {
      const ticks = state.ticks + 1;
      state.nextMaintenance =
        next === null ? null : new Date(next).toISOString();
      await schedule();
      await until(
        async (signal) =>
          state.sweeps === count &&
          state.ticks === ticks &&
          (await alarm(signal)) === expectedWake,
        `cron tick and maintenance ${count} completed`,
      );
    };
    await maintain(null, 1, earlier);
    assert.equal(
      await alarm(),
      earlier,
      "a clean cron cannot discard an earlier real alarm",
    );
    const maintenance = hold();
    state.holdMaintenance = maintenance;
    state.nextMaintenance = new Date(earlier - 30_000).toISOString();
    try {
      await schedule();
      await until(
        () => state.sweeps === 2 && state.ticks === 3,
        "cron starts both operations",
      );
      await result(await set(Date.now() + 50), 204);
      await until(
        () => state.ticks === 4,
        "another tick fires while maintenance is still waiting",
      );
    } finally {
      maintenance.release();
      state.holdMaintenance = null;
    }
    await until(
      async (signal) => (await alarm(signal)) === earlier - 30_000,
      "maintenance can advance the current alarm",
    );
    state.maintenanceUnavailable = true;
    const committed = Date.now() + 12_000;
    await maintain(committed, 3, committed);
    assert.equal(await alarm(), committed, "503 preserves committed wake");
    await result(
      await fetch(`${address}/api/failure`, { method: "POST" }),
      503,
    );
    assert.equal(
      await alarm(),
      committed,
      "a mutation fallback cannot postpone committed work",
    );
  } finally {
    tick.release();
  }
}
