// Independent receiver: verify the wire bytes with the Node 24 standard library.
import assert from "node:assert/strict";
import { createHmac, timingSafeEqual } from "node:crypto";
import { readFileSync } from "node:fs";
import { createServer } from "node:https";
import { createInterface } from "node:readline";
import { generateTestCertificate } from "./tls_fixture.mjs";

assert.equal(process.versions.node.split(".")[0], "24");
const host = "hook-fixture.example.test";
const path = process.argv[2];
const print = (value) => process.stdout.write(`${JSON.stringify(value)}\n`);
const uuid = /^[\da-f]{8}-(?:[\da-f]{4}-){3}[\da-f]{12}$/;
const schemas = new Map([
  ["card.created", []],
  ["card.moved", ["from_category", "to_category"]],
  ["card.commented", ["comment_id"]],
  ["card.comment_updated", ["comment_id"]],
  ["card.comment_deleted", ["comment_id"]],
]);
generateTestCertificate(path, host);
const tls = { key: readFileSync(`${path}/leaf.key`), cert: readFileSync(`${path}/leaf.pem`) };
const plans = new Map();
let keys = [];
let now;
let redirects = 0;
let deliveries = 0;
let hold = false;
const waiting = [];
const second = createServer(tls, (_request, response) => {
  ++redirects;
  response.writeHead(204).end();
});
const listen = (server) => new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
await listen(second);
const server = createServer(tls, async (request, response) => {
  try {
    assert.equal(request.method, "POST");
    assert.equal(request.headers["content-type"], "application/json");
    const eventId = request.headers["x-owlspace-event-id"];
    const timestamp = request.headers["x-owlspace-timestamp"];
    const signature = request.headers["x-owlspace-signature"];
    assert.match(eventId, uuid);
    assert.match(timestamp, /^\d+$/);
    assert(Math.abs(now - Number(timestamp)) <= 300);
    assert.match(signature, /^v1=[0-9a-f]{64}$/);
    const chunks = [];
    for await (const chunk of request) chunks.push(chunk);
    const raw = Buffer.concat(chunks);
    assert(raw.length <= 4096);
    const supplied = Buffer.from(signature.slice(3), "hex");
    const compare = (key, body) => timingSafeEqual(supplied,
      createHmac("sha256", key).update(`${timestamp}.${eventId}.`).update(body).digest());
    const matches = keys.filter((key) => compare(key, raw));
    assert.equal(matches.length, 1);
    assert(!compare(matches[0], Buffer.concat([raw, Buffer.from(" ")])));
    const body = JSON.parse(raw.toString("utf8"));
    assert.deepEqual(Object.keys(body).sort(), ["data", "event_id", "event_type", "occurred_at", "organization_id", "workspace_id"]);
    assert.equal(body.event_id, eventId);
    assert.match(body.organization_id, uuid);
    assert.match(body.workspace_id, uuid);
    assert.match(body.occurred_at, /^\d{4}-\d{2}-\d{2}T[\d:.]+Z$/);
    assert(Number.isFinite(Date.parse(body.occurred_at)));
    assert(schemas.has(body.event_type));
    const extra = schemas.get(body.event_type);
    assert.deepEqual(Object.keys(body.data).sort(), ["board_id", "card_id", "revision", ...extra].sort());
    assert.match(body.data.card_id, uuid);
    assert.match(body.data.board_id, uuid);
    assert(Number.isSafeInteger(body.data.revision));
    for (const field of extra) {
      if (field === "comment_id") assert.match(body.data[field], uuid);
      else assert.equal(typeof body.data[field], "string");
    }
    const status = plans.get(request.url)?.shift() ?? 204;
    if (status === 302) response.setHeader("location", `https://${host}:${second.address().port}/redirected`);
    ++deliveries;
    print({ route: request.url, eventId, type: body.event_type, data: body.data, timestamp: Number(timestamp), signature,
      key: keys.indexOf(matches[0]), raw: raw.toString("base64"), status });
    if (hold) await new Promise((resolve) => waiting.push(resolve));
    response.writeHead(status).end();
  } catch (error) {
    print({ error: String(error) });
    response.writeHead(400).end();
  }
});
await listen(server);
print({ port: server.address().port });
for await (const line of createInterface({ input: process.stdin })) {
  const command = JSON.parse(line);
  if (command.count) {
    print({ redirects, deliveries });
  } else {
    if (command.keys) keys = command.keys.map((key) => Buffer.from(key, "base64url"));
    if (command.now) now = command.now;
    if (command.route) plans.set(command.route, command.statuses);
    if (command.hold !== undefined) {
      hold = command.hold;
      if (!hold) for (const release of waiting.splice(0)) release();
    }
    print({ configured: true });
  }
}
