import assert from "node:assert/strict";
import { fork, spawn } from "node:child_process";
import { once } from "node:events";
import { mkdtemp, rm } from "node:fs/promises";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { TextDecoderStream } from "node:stream/web";
import { test } from "node:test";
import { setTimeout as delay } from "node:timers/promises";
import { URLSearchParams } from "node:url";
import WebSocket from "ws";

const secret = "gateway-contract-fixture-key";
const bearer = `Bearer ${secret}`;
const origin = "https://owlspace.test";
const workspace = "57000000-0000-4000-8000-000000000a08";
const machineId = "57000000-0000-4000-8000-000000000009";
const memberId = "member-id";
const taggedId = "account:admin-id";
const browserPath = `/api/browser/ws?workspace_id=${workspace}`;
const machinePath = (generation) =>
  `/api/machine/ws?workspace_id=${workspace}&generation=${generation}`;
const machineHeaders = { authorization: "Bearer machine-token" };
const browserHeaders = (member, site = origin) => ({
  origin: site,
  cookie: `session=${member}`,
});

const deadlineMs = 7_000;

async function until(check, description) {
  const signal = AbortSignal.timeout(deadlineMs);
  try {
    while (!signal.aborted) {
      const result = await check(signal);
      signal.throwIfAborted();
      if (result) return result;
      await delay(15, undefined, { signal });
    }
  } catch (error) {
    if (!signal.aborted) throw error;
  }
  assert.fail(`Timed out waiting for ${description}`);
}

async function listen(server) {
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  return server.address().port;
}

function hold() {
  let release;
  const waiting = new Promise((resolve) => {
    release = resolve;
  });
  return { waiting, release };
}

async function coreFixture(t) {
  const state = {
    auth: [],
    events: [],
    requests: [],
    epoch: 0,
    holdOpen: null,
    holdBrowserAuth: null,
    pendingEpochs: new Set(),
    prematureFrames: [],
    holdFrame: null,
    holdTick: null,
    holdSse: null,
    ticks: 0,
    sweeps: 0,
  };
  const respond = (res, status, data) => {
    res.writeHead(status, { "content-type": "application/json" });
    res.end(data === undefined ? null : JSON.stringify(data));
  };
  const server = createServer(async (req, res) => {
    const url = new URL(req.url, "http://fixture");
    const path = url.pathname;
    if (path.startsWith("/internal/") && req.headers.authorization !== bearer)
      return respond(res, 401);
    if (path === "/internal/ws/auth" || path === "/internal/ws/event") {
      const chunks = [];
      for await (const chunk of req) chunks.push(chunk);
      const body = JSON.parse(Buffer.concat(chunks));
      if (path.endsWith("/auth")) {
        state.auth.push(body.kind);
        if (body.workspace_id !== workspace) return respond(res, 403);
        let principal;
        if (body.kind === "browser") {
          if (state.holdBrowserAuth) {
            const gate = state.holdBrowserAuth;
            state.holdBrowserAuth = null;
            const status = await gate.waiting;
            if (status !== undefined) return respond(res, status);
          }
          if (req.headers.origin !== origin) return respond(res, 403);
          principal = req.headers.cookie?.split("=")[1];
          if (![memberId, taggedId].includes(principal))
            return respond(res, 401);
        } else {
          if (body.token !== "machine-token") return respond(res, 401);
          if (!body.generation) return respond(res, 403);
          principal = machineId;
        }
        const carrier = {
          kind: body.kind,
          workspace_id: workspace,
          principal_id: principal,
          epoch: ++state.epoch,
        };
        if (body.kind === "machine") carrier.machine_id = machineId;
        return respond(res, 200, carrier);
      }
      state.events.push(body);
      if (body.event.type === "ws_open" && state.holdOpen) {
        const gate = state.holdOpen;
        state.holdOpen = null;
        state.pendingEpochs.add(body.carrier.epoch);
        const status = await gate.waiting;
        state.pendingEpochs.delete(body.carrier.epoch);
        return respond(res, status ?? 204);
      }
      if (
        body.event.type === "machine_frame" &&
        state.pendingEpochs.has(body.carrier.epoch)
      ) {
        state.prematureFrames.push(body);
      }
      if (body.event.type === "machine_frame" && state.holdFrame) {
        const gate = state.holdFrame;
        state.holdFrame = null;
        await gate.waiting;
      }
      return respond(res, 204);
    }
    if (
      path === "/internal/jobs/tick" ||
      path === "/internal/jobs/maintenance"
    ) {
      if (path.endsWith("/tick")) {
        state.ticks++;
        if (state.holdTick) await state.holdTick.waiting;
      } else {
        state.sweeps++;
        if (state.maintenanceUnavailable) {
          res.writeHead(503, {
            "x-owlspace-next-wake-at": state.nextMaintenance,
          });
          return res.end("maintenance partly failed");
        }
      }
      return respond(res, 200, {
        processed: 0,
        next_wake_at: path.endsWith("/maintenance")
          ? (state.nextMaintenance ?? null)
          : null,
      });
    }
    if (path === "/healthz") return respond(res, 200, { status: "ok" });
    state.requests.push({ path, headers: req.headers });
    if (path === "/api/mcp") {
      if (req.method !== "POST") {
        res.writeHead(405, { allow: "POST" });
        return res.end();
      }
      const chunks = [];
      for await (const chunk of req) chunks.push(chunk);
      res.writeHead(200, {
        "content-type": "text/event-stream",
        "cache-control": "public, max-age=120",
        "mcp-protocol-version": "2026-07-28",
        "x-owlspace-next-wake-at": new Date(Date.now() + 180_000).toISOString(),
      });
      res.write(`data: ${Buffer.concat(chunks).toString()}\n\n`);
      await state.holdSse?.waiting;
      return res.end("data: end\n\n");
    }
    if (path.startsWith("/api/oauth/") && req.method === "POST") {
      const chunks = [];
      for await (const chunk of req) chunks.push(chunk);
      res.setHeader("cache-control", "no-store");
      return respond(res, 200, {
        path,
        method: req.method,
        form: Buffer.concat(chunks).toString(),
        contentType: req.headers["content-type"],
      });
    }
    if (path === "/api/failure") return respond(res, 503);
    if (path === "/api/deadline")
      res.setHeader("x-owlspace-next-wake-at", state.hint);
    if (path === "/app/oauth/authorize") {
      res.writeHead(302, { location: "/app/signin" });
      return res.end();
    }
    if (path.startsWith("/.well-known/"))
      res.setHeader("mcp-protocol-version", "2025-11-25");
    return respond(res, 200, { path: req.url });
  });
  const port = await listen(server);
  t.after(() => {
    server.closeAllConnections();
    server.close();
  });
  return { state, origin: `http://127.0.0.1:${port}` };
}

async function gateway(t, mode, core, retries = 2, browserLimit) {
  let child;
  let address, privateAddress, ready;
  let output = "";
  if (mode === "rust") {
    assert.ok(
      process.env.OWLSPACE_GATEWAY_BIN,
      "run via make gateway-contract-test or set OWLSPACE_GATEWAY_BIN",
    );
    // Reserve both addresses simultaneously, then hand the explicit binds to the binary.
    // No production log format is part of this fixture's startup protocol.
    const publicSocket = createServer();
    const privateSocket = createServer();
    let publicPort, privatePort;
    try {
      publicPort = await listen(publicSocket);
      privatePort = await listen(privateSocket);
    } finally {
      await Promise.all(
        [publicSocket, privateSocket].map(async (server) => {
          if (server.listening) {
            const closed = once(server, "close");
            server.close();
            await closed;
          }
        }),
      );
    }
    address = `http://127.0.0.1:${publicPort}`;
    privateAddress = `http://127.0.0.1:${privatePort}`;
    child = spawn(process.env.OWLSPACE_GATEWAY_BIN, ["--mode", "gateway"], {
      env: {
        ...process.env,
        OWLSPACE_BIND: `127.0.0.1:${publicPort}`,
        OWLSPACE_CORE_URL: core.origin,
        OWLSPACE_GATEWAY_INTERNAL_BIND: `127.0.0.1:${privatePort}`,
        RUST_LOG: "info",
        NO_COLOR: "1",
        OWLSPACE_INTERNAL_SHARED_SECRET: secret,
      },
    });
  } else {
    const state = await mkdtemp(join(tmpdir(), "owlspace-wrangler-"));
    child = fork(
      "node_modules/wrangler/bin/wrangler.js",
      [
        "dev",
        "--local",
        "--config",
        "tests/wrangler.jsonc",
        "--port",
        "0",
        "--ip",
        "127.0.0.1",
        "--test-scheduled",
        "--persist-to",
        state,
        "--var",
        `CORE_ORIGIN:${core.origin}`,
        "--var",
        `INTERNAL_SHARED_SECRET:${secret}`,
        ...(browserLimit === undefined
          ? []
          : ["--var", `MAX_BROWSER_WS_PER_WORKSPACE:${browserLimit}`]),
      ],
      { silent: true, env: { ...process.env, WRANGLER_SEND_METRICS: "false" } },
    );
    t.after(async () => {
      await stop(child);
      await rm(state, { recursive: true, force: true });
    });
  }
  if (mode === "rust") t.after(() => stop(child));
  child.stdout.on("data", (chunk) => {
    output += chunk;
  });
  child.stderr.on("data", (chunk) => {
    output += chunk;
  });
  let spawnError;
  child.on("error", (error) => {
    spawnError = error;
  });
  if (mode !== "rust") {
    try {
      const [message] = await once(child, "message", {
        signal: AbortSignal.timeout(7_000),
      });
      ready = JSON.parse(message);
      assert.equal(ready.event, "DEV_SERVER_READY");
      assert.equal(ready.ip, "127.0.0.1");
      assert.ok(
        Number.isInteger(ready.port) && ready.port > 0 && ready.port <= 65535,
      );
      address = `http://${ready.ip}:${ready.port}`;
      privateAddress = `${address}/__fixture/private`;
    } catch (error) {
      throw new Error(
        `Wrangler did not send its IPC readiness message:\n${output}`,
        { cause: error },
      );
    }
  }
  const probe = (url, signal) =>
    fetch(url, {
      signal: AbortSignal.any([signal, AbortSignal.timeout(500)]),
    }).catch(() => null);
  try {
    await until(async (signal) => {
      assert.ifError(spawnError);
      assert.equal(child.exitCode, null, output);
      const publicHealth = await probe(`${address}/healthz`, signal);
      if (!publicHealth) return false;
      const healthy = publicHealth.ok;
      await publicHealth.body?.cancel();
      if (!healthy || mode !== "rust") return healthy;
      // The private listener binds separately. Any HTTP response proves the bind.
      const privateHealth = await probe(`${privateAddress}/healthz`, signal);
      await privateHealth?.body?.cancel();
      return privateHealth !== null && child.exitCode === null;
    }, `Gateway (${mode}) health at ${address}`);
  } catch (error) {
    // The binary cannot inherit the reserved sockets. Retry only an observed bind
    // collision in the handoff window, never a configuration or protocol failure.
    if (
      mode === "rust" &&
      retries > 0 &&
      child.exitCode !== null &&
      /address already in use/i.test(output)
    ) {
      return gateway(t, mode, core, retries - 1);
    }
    throw error;
  }

  return { address, privateAddress };
}

async function stop(child) {
  if (!child.pid || child.exitCode !== null || child.signalCode !== null)
    return;
  const stopped = once(child, "exit", { signal: AbortSignal.timeout(5_000) });
  child.kill();
  try {
    await stopped;
  } catch (error) {
    child.kill("SIGKILL");
    throw error;
  }
}

function dial(address, path, headers) {
  return new WebSocket(address.replace(/^http/, "ws") + path, {
    headers,
    handshakeTimeout: deadlineMs,
  });
}

async function rejectSocket(address, path, headers, status) {
  const socket = dial(address, path, headers);
  try {
    const response = await new Promise((resolve, reject) => {
      socket.once("open", () => reject(new Error("unexpected upgrade")));
      socket.once("error", reject);
      socket.once("unexpected-response", (_request, reply) => {
        reply.resume();
        resolve(reply);
      });
    });
    assert.equal(response.statusCode, status);
    return response.headers;
  } finally {
    // Terminating an unfinished upgrade can emit an error after settlement.
    socket.on("error", () => {});
    socket.terminate();
  }
}

async function connect(t, address, path, headers) {
  const socket = dial(address, path, headers);
  const inbox = [];
  let upgrade;
  socket.once("upgrade", (response) => {
    upgrade = response;
  });
  socket.on("message", (msg) => inbox.push(msg.toString()));
  t.after(() => socket.terminate());
  await once(socket, "open");
  return { socket, inbox, upgrade };
}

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
        ...["project_roots_unavailable", "multi_root_unsupported"].map(
          (reason) => [
            "work",
            {
              card_id: "57000000-0000-4000-8000-000000000001",
              board_id: "57000000-0000-4000-8000-000000000002",
            },
            { type: "not_accepted", reason },
          ],
        ),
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
          "project_roots_unavailable",
          "multi_root_unsupported",
        ].includes(response.reason);
        const frame = {
          type: "wakeup",
          wire_version: multi ? 2 : 1,
          delivery_id: "57000000-0000-4000-8000-000000000007",
          attempt_generation: 4,
          workspace_id: firstCarrier.workspace_id,
          machine_id: firstCarrier.machine_id,
          target_agent_id: "57000000-0000-4000-8000-000000000010",
          purpose,
          claim_by: "2027-01-01T00:00:00Z",
          route: multi
            ? {
                mode: "project",
                project_id: "57000000-0000-4000-8000-000000000011",
                name: "multi",
                binding_version: 15,
              }
            : response.type === "receipt"
              ? {
                  mode: "project",
                  project_id: "57000000-0000-4000-8000-000000000011",
                  primary_root_id: "57000000-0000-4000-8000-000000000012",
                  name: "single",
                }
              : { mode: "greenfield" },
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
        };
        const before = state.events.length;
        if (inbound.type === "receipt") {
          first.socket.send(
            JSON.stringify({ type: "not_accepted", reason: "capacity" }),
          );
          first.socket.send(
            JSON.stringify({
              ...inbound,
              type: "not_accepted",
              reason: "deferred",
            }),
          );
        }
        first.socket.send(
          JSON.stringify(
            inbound.type === "receipt"
              ? { ...inbound, unknown: "must stay at the gateway" }
              : inbound,
          ),
        );
        assert.deepEqual(
          await until(() => state.events[before], `forwarded ${inbound.type}`),
          {
            carrier: firstCarrier,
            event: { type: "machine_frame", frame: inbound },
          },
        );
      }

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
      const machineEventCount = () =>
        state.events.filter((item) => item.event.type === "machine_frame")
          .length;
      const beforeBrowserFrame = machineEventCount();
      browser.socket.send(
        JSON.stringify({ type: "binding_ack", binding_version: 123 }),
      );
      browser.socket.send("ping");
      await until(
        () => browser.inbox.shift() === "pong",
        "Browser local keepalive",
      );
      assert.equal(machineEventCount(), beforeBrowserFrame);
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
  const beforeFallback = Date.now();
  await result(await fetch(`${address}/api/failure`, { method: "POST" }), 503);
  await until(async (signal) => {
    const deadline = await alarm(signal);
    return (
      deadline >= beforeFallback + 29_000 && deadline <= Date.now() + 31_000
    );
  }, "5xx fallback alarm");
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
    assert.equal(await alarm(), earlier);
    tick.release();
    const completions = async (signal) =>
      (
        await fetch(`${address}/__fixture/scheduler-completions`, { signal })
      ).json();
    await until(
      async (signal) => (await completions(signal)).alarms === 1,
      "completion of the paused Core tick alarm",
    );
    assert.equal(await alarm(), earlier);
    const maintain = async (next, count) => {
      state.nextMaintenance = new Date(next).toISOString();
      await result(
        await fetch(`${address}/__scheduled?cron=0%20*/6%20*%20*%20*`),
        200,
      );
      await until(
        async (signal) => (await completions(signal)).maintenance === count,
        `maintenance ${count} completed`,
      );
      assert.equal(state.sweeps, count);
    };
    await maintain(earlier + 60_000, 1);
    assert.equal(
      await alarm(),
      earlier,
      "maintenance cannot postpone an earlier alarm",
    );
    await maintain(earlier - 30_000, 2);
    assert.equal(
      await alarm(),
      earlier - 30_000,
      "maintenance can advance the current alarm",
    );
    state.maintenanceUnavailable = true;
    const committed = Date.now() + 12_000;
    await maintain(committed, 3);
    assert.equal(await alarm(), committed, "503 preserves committed wake");
  } finally {
    tick.release();
  }
}

test(
  "WorkspaceHub bounds Browser admission before Core auth",
  { timeout: 45_000 },
  async (t) => {
    const core = await coreFixture(t);
    const { address } = await gateway(t, "wrangler", core, 2, 2);
    const legacy = await connect(
      t,
      address,
      `/__fixture/legacy-browser?workspace_id=${workspace}`,
      {},
    );
    const initialInstance = legacy.upgrade.headers["x-fixture-hub-instance"];
    assert.ok(initialInstance);
    // Let workerd's 10-second idle timer evict the object. The same socket
    // must answer from a new instance before we use it to fill a quota slot.
    await delay(11_000);
    legacy.socket.send("fixture:hub-instance");
    const resumedInstance = await until(
      () => legacy.inbox[0],
      "hibernated Browser socket to resume",
    );
    assert.notEqual(resumedInstance, initialInstance);

    const gate = hold();
    core.state.holdBrowserAuth = gate;
    const pending = rejectSocket(
      address,
      browserPath,
      browserHeaders(memberId),
      401,
    );
    try {
      await until(() => core.state.auth.length === 1, "held Browser auth");
      const headers = await rejectSocket(
        address,
        browserPath,
        browserHeaders(taggedId),
        503,
      );
      assert.equal(headers["retry-after"], "1");
      assert.deepEqual(
        core.state.auth,
        ["browser"],
        "overflow never reaches Core auth",
      );
      await connect(t, address, machinePath("unlimited"), machineHeaders);
      assert.deepEqual(core.state.auth, ["browser", "machine"]);
    } finally {
      gate.release(401);
      await pending;
    }
    await connect(t, address, browserPath, browserHeaders(memberId));
    await rejectSocket(address, browserPath, browserHeaders(taggedId), 503);
    const closed = once(legacy.socket, "close");
    legacy.socket.close();
    await closed;
    await connect(t, address, browserPath, browserHeaders(taggedId));
    assert.deepEqual(core.state.auth, [
      "browser",
      "machine",
      "browser",
      "browser",
    ]);
  },
);
