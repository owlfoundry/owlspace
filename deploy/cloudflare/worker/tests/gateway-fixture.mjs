import assert from "node:assert/strict";
import { fork, spawn } from "node:child_process";
import { once } from "node:events";
import { mkdtemp, rm } from "node:fs/promises";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { setTimeout as delay } from "node:timers/promises";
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
    eventJson: [],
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
    state.requests.push({ path, headers: req.headers });
    if (path.startsWith("/internal/") && req.headers.authorization !== bearer)
      return respond(res, 401);
    if (path === "/internal/ws/auth" || path === "/internal/ws/event") {
      const chunks = [];
      for await (const chunk of req) chunks.push(chunk);
      const json = Buffer.concat(chunks).toString();
      const body = JSON.parse(json);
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
      state.eventJson.push(json);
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
        if (state.holdMaintenance) await state.holdMaintenance.waiting;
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
        "--inspector-port",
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

export {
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
};
