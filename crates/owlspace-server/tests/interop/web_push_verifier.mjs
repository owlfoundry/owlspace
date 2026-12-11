// Independent receiver: all cryptography here uses the Node 24 standard library.
import assert from "node:assert/strict";
import {
  createDecipheriv,
  createECDH,
  createPublicKey,
  hkdfSync,
  randomBytes,
  verify,
} from "node:crypto";
import { readFileSync } from "node:fs";
import { createServer } from "node:https";
import { createInterface } from "node:readline";
import { generateTestCertificate } from "./tls_fixture.mjs";

assert.equal(process.versions.node.split(".")[0], "24");
const host = "push-fixture.example.test";
const subject = "mailto:push@example.test";
const b64 = (value) => Buffer.from(value, "base64url");
const print = (value) => process.stdout.write(`${JSON.stringify(value)}\n`);

function decrypt(body, ua, auth) {
  assert(body.length > 102 && body.length <= 4096);
  const salt = body.subarray(0, 16);
  assert.equal(body.readUInt32BE(16), 4096);
  assert.equal(body[20], 65);
  const sender = body.subarray(21, 86);
  assert.equal(sender[0], 4);
  const shared = ua.computeSecret(sender);
  const info = Buffer.concat([Buffer.from("WebPush: info\0"), ua.getPublicKey(), sender]);
  const ikm = hkdfSync("sha256", shared, auth, info, 32);
  const key = hkdfSync("sha256", ikm, salt, "Content-Encoding: aes128gcm\0", 16);
  const nonce = hkdfSync("sha256", ikm, salt, "Content-Encoding: nonce\0", 12);
  const decipher = createDecipheriv("aes-128-gcm", key, nonce);
  decipher.setAuthTag(body.subarray(-16));
  const data = Buffer.concat([decipher.update(body.subarray(86, -16)), decipher.final()]);
  assert.equal(data.at(-1), 2);
  return { plaintext: data.subarray(0, -1), sender };
}

// RFC 8291 section 5 and appendix A.
const exampleUA = createECDH("prime256v1");
exampleUA.setPrivateKey(b64("q1dXpw3UpT5VOmu_cf_v6ih07Aems3njxI-JWgLcM94"));
const exampleAuth = b64("BTBZMqHH6r4Tts7J_aSIgg");
const example = b64(
  "DGv6ra1nlYgDCS1FRnbzlwAAEABBBP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27ml" +
    "mlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A_yl95bQpu6cVPT" +
    "pK4Mqgkf1CXztLVBSt2Ks3oZwbuwXPXLWyouBWLVWGNWQexSgSxsj_Qulcy4a-fN",
);
assert.equal(decrypt(example, exampleUA, exampleAuth).plaintext.toString(),
  "When I grow up, I want to be a watermelon");
const corrupted = Buffer.from(example);
corrupted[corrupted.length - 1] ^= 1;
assert.throws(() => decrypt(corrupted, exampleUA, exampleAuth));
if (process.argv.includes("--self-test")) process.exit(0);

const path = process.argv[2];
generateTestCertificate(path, host);

const ua = createECDH("prime256v1");
ua.generateKeys();
const auth = randomBytes(16);
const vapid = createECDH("prime256v1");
vapid.generateKeys();
const counts = {};
let capability;
let held;

function checkVapid(value, port) {
  const authorization = /^vapid t=([\w.-]+), k=([\w-]+)$/.exec(value);
  assert(authorization);
  const [, jwt, key] = authorization;
  assert.equal(key, capability);
  const publicKey = b64(key);
  assert.equal(publicKey.length, 65);
  assert.equal(publicKey[0], 4);
  const [header, claims, signature, extra] = jwt.split(".");
  assert.equal(extra, undefined);
  assert.deepEqual(JSON.parse(b64(header)), { typ: "JWT", alg: "ES256" });
  const fields = JSON.parse(b64(claims));
  assert.deepEqual(Object.keys(fields).sort(), ["aud", "exp", "sub"]);
  assert.equal(fields.aud, `https://${host}:${port}`);
  assert.equal(fields.sub, subject);
  const lifetime = fields.exp - Math.floor(Date.now() / 1000);
  assert(Number.isInteger(fields.exp) && Math.abs(lifetime - 12 * 3600) < 60);
  assert.equal(b64(signature).length, 64);
  const keyObject = createPublicKey({ format: "jwk", key: {
    kty: "EC", crv: "P-256", x: publicKey.subarray(1, 33).toString("base64url"),
    y: publicKey.subarray(33).toString("base64url"),
  } });
  const input = Buffer.from(`${header}.${claims}`, "ascii");
  const signed = b64(signature);
  assert(verify("sha256", input, { key: keyObject, dsaEncoding: "ieee-p1363" }, signed));
  signed[0] ^= 1;
  assert(!verify("sha256", input, { key: keyObject, dsaEncoding: "ieee-p1363" }, signed));
  return publicKey;
}

const server = createServer({ key: readFileSync(`${path}/leaf.key`), cert: readFileSync(`${path}/leaf.pem`) },
  async (request, response) => {
    const route = request.url;
    counts[route] = (counts[route] ?? 0) + 1;
    if (route === "/second") {
      response.writeHead(201).end();
      return;
    }
    try {
      assert.equal(request.method, "POST");
      assert.equal(request.socket.servername, host);
      assert.equal(request.headers["content-encoding"], "aes128gcm");
      assert.equal(request.headers.ttl, "86400");
      const vapidPoint = checkVapid(request.headers.authorization, server.address().port);
      const bytes = [];
      for await (const chunk of request) bytes.push(chunk);
      const { plaintext, sender } = decrypt(Buffer.concat(bytes), ua, auth);
      assert.notDeepEqual(sender, vapidPoint);
      const payload = JSON.parse(plaintext);
      assert.deepEqual(Object.keys(payload).sort(), ["category", "tag", "target"]);
      assert.equal(payload.target, "/app/inbox");
      assert.match(payload.tag, /^[0-9a-f]{64}$/);
      assert.equal(request.headers.urgency,
        { needs_action: "high", mention: "normal", system: "low", update: "low" }[payload.category]);
      if ((route === "/held" || route === "/held-gone") && counts[route] === 1) {
        assert.equal(held, undefined);
        held = response;
      } else {
        if (route === "/redirect") response.setHeader("location", `https://${host}:${server.address().port}/second`);
        const status = route === "/retry" && counts[route] === 1 ? 503 : route === "/gone" ? 410 : route === "/redirect" ? 302 : 201;
        response.writeHead(status).end("Ignored response body");
      }
      print({ route, payload, sender: sender.toString("base64url") });
    } catch (error) {
      response.writeHead(500).end();
      console.error(error);
      process.exitCode = 1;
      server.close();
      print({ error: String(error) });
    }
  });

const commands = createInterface({ input: process.stdin });
commands.on("line", (line) => {
  const command = JSON.parse(line);
  if (command.capability) {
    assert.equal(command.capability, vapid.getPublicKey().toString("base64url"));
    capability = command.capability;
    print({ configured: true });
  } else if (command.release) {
    assert(held);
    held.writeHead(command.release).end();
    held = undefined;
  } else if (command.stats) {
    print({ counts });
  }
});
commands.on("close", () => server.close());
server.listen(0, "127.0.0.1", () => print({
  port: server.address().port,
  vapid: vapid.getPublicKey().toString("base64url"),
  private: Buffer.concat([Buffer.alloc(32 - vapid.getPrivateKey().length), vapid.getPrivateKey()]).toString("base64url"),
  p256dh: ua.getPublicKey().toString("base64url"),
  auth: auth.toString("base64url"),
}));
