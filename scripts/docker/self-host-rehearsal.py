#!/usr/bin/env python3
"""Black-box client and disposable MCP endpoint for rehearse-self-host.sh."""

import base64
import contextlib
import datetime
import hashlib
import hmac
import http.client
import http.server
import json
import os
from pathlib import Path
import secrets
import socket
import struct
import subprocess
import sys
import time
from urllib.parse import quote, urlsplit
from uuid import uuid4

BROWSER = "/api/browser"
MACHINE = "/api/machine"
EMAIL = "self-host-rehearsal@example.test"
PAYLOAD = b"OwlSpace recovery rehearsal\n\x00\xff\r\n"
DIGEST = hashlib.sha256(PAYLOAD).hexdigest()


class RehearsalError(Exception):
    """Message contains only safe diagnostics, never response bodies or signed URLs."""


def require(condition, message):
    if not condition:
        raise RehearsalError(message)


def exchange(port, method, path, body=None, headers=None):
    connection = http.client.HTTPConnection("127.0.0.1", port, timeout=15)
    try:
        connection.request(method, path, body=body, headers=headers or {})
        response = connection.getresponse()
        return response.status, response.headers, response.read()
    finally:
        connection.close()


def expect(status, data, expected, label):
    if status != expected:
        # Print only the fact of failure. Server data might include credentials.
        raise RehearsalError(f"{label}: HTTP {status}, expected {expected}")
    return data


class Browser:
    def __init__(self, port):
        self.port = port
        self.origin = f"http://127.0.0.1:{port}"
        self.cookie = None
        self.csrf = None

    def request(self, method, path, expected=200, data=None, *, binary=None, headers=None):
        request_headers = {"Origin": self.origin, "Idempotency-Key": str(uuid4())}
        if self.cookie:
            request_headers["Cookie"] = self.cookie
        if self.csrf:
            request_headers["X-OwlSpace-CSRF"] = self.csrf
        body = binary
        if data is not None:
            request_headers["Content-Type"] = "application/json"
            body = json.dumps(data).encode()
        request_headers.update(headers or {})
        status, response_headers, result = exchange(self.port, method, path, body, request_headers)
        # Paths passed here are fixed routes or resource IDs, never presigned URLs.
        return response_headers, expect(status, result, expected, f"{method} {path.partition('?')[0]}")

    def api(self, method, path, expected=200, data=None):
        _, content = self.request(method, path, expected, data)
        return json.loads(content) if content else None

    def login(self, setup=False):
        password = os.environ["REHEARSAL_OWNER_PASSWORD"]
        login = {"email": EMAIL, "password": password}
        if setup:
            self.request("GET", "/setup", headers={"Accept": "text/html"})
            self.api("GET", BROWSER + "/setup", 204)
            self.api("POST", BROWSER + "/setup", 201, {**login, "display_name": "Rehearsal Owner"})
        headers, _ = self.request("POST", BROWSER + "/auth/login", data=login)
        self.cookie = headers["Set-Cookie"].partition(";")[0]
        session = self.api("GET", BROWSER + "/auth/session")
        self.csrf = session["csrf_token"]
        org, = session["organizations"]
        self.organization = org["organization_id"]
        self.workspace = next(ws["workspace_id"] for ws in org["workspaces"] if ws["is_default"])
        self.org = f"{BROWSER}/organizations/{self.organization}"
        self.root = f"{self.org}/workspaces/{self.workspace}"

    def board(self):
        return self.api("POST", self.root + "/boards", 201, {"name": "Rehearsal"})

    def card(self, board, title):
        path = f"{self.root}/boards/{board['id']}"
        columns = self.api("GET", path + "/columns")
        column = next(c for c in columns if c["category"] == "backlog" and c["is_default_for_category"])
        return self.api("POST", path + "/cards", 201, {
            "title": title, "position": 10, "column_id": column["id"],
            "expected_column_revision": column["revision"],
            "expected_board_revision": board["revision"],
        })


def s3_request(port, method, url, expected, body=None, headers=None):
    # Emulate split-horizon DNS: the Compose network sees s3:7070; the host
    # reaches the same endpoint on its loopback port without changing the signed Host.
    target = urlsplit(url)
    require(target.scheme == "http" and target.netloc == "s3:7070", "unexpected S3 endpoint")
    require("X-Amz-Signature=" in target.query, "expected a presigned S3 request")
    status, response, data = exchange(
        port, method, target.path + "?" + target.query, body,
        {"Host": target.netloc, **(headers or {})},
    )
    return response, expect(status, data, expected, f"presigned S3 {method}")


def upload(browser, s3_port=None):
    root = browser.root + "/space-files"
    intent = browser.api("POST", root + "/upload-intents", 201, {
        "path": "rehearsal.bin", "expected_revision": 0, "operation_id": str(uuid4()),
        "declared_size_bytes": len(PAYLOAD), "sha256": DIGEST, "content_type": "application/octet-stream",
    })
    target = intent["upload"]
    if s3_port:
        require(target["kind"] == "s3", "expected a presigned upload")
        require(urlsplit(target["url"]).path.startswith("/owlspace-files/stage-"), "unexpected staging prefix")
        s3_request(s3_port, "PUT", target["url"], 200, PAYLOAD, {
            "x-amz-checksum-sha256": target["checksum_sha256"],
            "Content-Length": str(target["content_length"]),
        })
    else:
        require(target["kind"] == "local", "expected a local upload")
        browser.request("PUT", target["url"], 204, binary=PAYLOAD)
    published = browser.api("POST", f"{root}/upload-intents/{intent['intent_id']}/publish")
    require(published["sha256"] == DIGEST, "published digest differs")
    return f"{root}/{published['path_id']}/versions/{published['version_id']}/download"


def download(browser, path, s3_port=None):
    signed = browser.api("POST", path)["url"]
    if s3_port:
        headers, data = s3_request(s3_port, "GET", signed, 200)
    else:
        require(signed.startswith("/downloads/"), "expected a local download")
        status, headers, data = exchange(browser.port, "GET", signed)
        expect(status, data, 200, "local signed download")
    require(headers.get("Content-Disposition", "").startswith("attachment"), "missing attachment disposition")
    require(hashlib.sha256(data).hexdigest() == DIGEST and data == PAYLOAD, "downloaded bytes differ")
    return signed


def local_write(port, state_file):
    browser = Browser(port)
    browser.api("GET", "/readyz")
    browser.login(setup=True)
    board = browser.board()
    card = browser.card(board, "Card before backup")
    file_path = upload(browser)
    download(browser, file_path)
    webhook = browser.api("POST", browser.org + "/webhooks", 201, {
        "url": "https://webhook.example.test/rehearsal", "event_types": ["card.created"],
        "signing_secret": secrets.token_urlsafe(32), "enabled": False,
    })
    require("signing_secret" not in webhook, "webhook returned its write-only secret")
    connector = browser.api("POST", browser.root + "/connectors", 201, {
        "scope": "workspace", "slug": "rehearsal", "title": "Rehearsal connector",
        "endpoint_url": "http://fixture:8000/mcp", "auth_kind": "bearer", "refresh": True,
        "credentials": {"bearer": os.environ["REHEARSAL_CONNECTOR_TOKEN"]},
    })
    require(connector["status"] == "ready" and connector["tool_count"] == 1, "connector catalog did not initialize")
    # IDs only; credentials must come from the restored configuration/database.
    Path(state_file).write_text(json.dumps({
        "card": card["card_number"], "file": file_path, "connector": connector["id"],
        "webhook": webhook["id"], "catalog_revision": connector["catalog_revision"],
    }), encoding="utf-8")
    print("A: provisioned owner, Card, local file, encrypted webhook and authenticated Connector", flush=True)


def local_verify(port, state_file):
    browser = Browser(port)
    # Startup/readyz decrypts a stored webhook signing envelope, even disabled.
    browser.api("GET", "/readyz")
    browser.login()
    state = json.loads(Path(state_file).read_text(encoding="utf-8"))
    card = browser.api("GET", f"{browser.root}/cards/{state['card']}")
    require(card["title"] == "Card before backup", "original Card not restored")
    download(browser, state["file"])
    webhook = browser.api("GET", f"{browser.org}/webhooks/{state['webhook']}")
    require(webhook["event_types"] == ["card.created"], "original webhook not restored")
    connector = browser.api("POST", f"{browser.root}/connectors/{state['connector']}/refresh")
    require(connector["status"] == "ready" and connector["tool_count"] == 1
            and connector["catalog_revision"] > state["catalog_revision"],
            "Connector did not use the original encrypted credential after restore")
    print(f"A: restored Card and signed file (SHA-256 {DIGEST}); webhook key and Connector verified", flush=True)


class ConnectorFixture(http.server.BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass  # Never log headers, payloads, or query strings.

    def do_GET(self):
        self.send_response(200 if self.path == "/health" else 405)
        self.end_headers()

    def do_POST(self):
        if self.path != "/mcp" or not hmac.compare_digest(
            self.headers.get("Authorization", ""), "Bearer " + os.environ["REHEARSAL_CONNECTOR_TOKEN"],
        ):
            self.send_response(401)
            self.end_headers()
            return
        rpc = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        if "id" not in rpc:
            self.send_response(202)
            self.end_headers()
            return
        if rpc["method"] == "initialize":
            result = {"protocolVersion": "2025-11-25", "capabilities": {"tools": {}},
                      "serverInfo": {"name": "rehearsal", "version": "1"}}
        elif rpc["method"] == "tools/list":
            result = {"tools": [{"name": "fixture_tool", "description": "Rehearsal fixture",
                                 "inputSchema": {"type": "object"}}]}
        else:
            self.send_response(400)
            self.end_headers()
            return
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.end_headers()
        self.wfile.write(json.dumps({"jsonrpc": "2.0", "id": rpc["id"], "result": result}).encode())


def create_s3_bucket(port):
    # Sign one control-plane request. All payload IO uses URLs signed by Core.
    path = "/owlspace-files"
    empty = hashlib.sha256(b"").hexdigest()
    date = datetime.datetime.now(datetime.timezone.utc).strftime("%Y%m%dT%H%M%SZ")
    day = date[:8]
    scope = f"{day}/us-east-1/s3/aws4_request"
    signed = "host;x-amz-content-sha256;x-amz-date"
    canonical = f"PUT\n{path}\n\nhost:s3:7070\nx-amz-content-sha256:{empty}\nx-amz-date:{date}\n\n{signed}\n{empty}"
    signing_key = ("AWS4" + os.environ["ROOT_SECRET_KEY"]).encode()
    for component in (day, "us-east-1", "s3", "aws4_request"):
        signing_key = hmac.digest(signing_key, component.encode(), "sha256")
    string_to_sign = f"AWS4-HMAC-SHA256\n{date}\n{scope}\n{hashlib.sha256(canonical.encode()).hexdigest()}"
    signature = hmac.digest(signing_key, string_to_sign.encode(), "sha256").hex()
    headers = {
        "Host": "s3:7070", "x-amz-content-sha256": empty, "x-amz-date": date,
        "Authorization": f"AWS4-HMAC-SHA256 Credential={os.environ['ROOT_ACCESS_KEY']}/{scope}, "
                         f"SignedHeaders={signed}, Signature={signature}",
    }
    wait_until(lambda: s3_is_running(port), "S3 endpoint did not start")
    status, _, data = exchange(port, "PUT", path, b"", headers)
    expect(status, data, 200, "create private S3 bucket")


def s3_is_running(port):
    try:
        return exchange(port, "GET", "/")[0] in (200, 403)
    except (OSError, http.client.HTTPException):
        return False


def wait_until(check, message, timeout=20):
    deadline = time.monotonic() + timeout
    while not check():
        require(time.monotonic() < deadline, message)
        time.sleep(0.2)


class WebSocket:
    """Minimal RFC 6455 client for bounded unfragmented fixture messages."""

    def __init__(self, resources, port, path, headers):
        self.socket = resources.enter_context(socket.create_connection(("127.0.0.1", port), timeout=10))
        self.reader = resources.enter_context(self.socket.makefile("rb"))
        nonce = base64.b64encode(secrets.token_bytes(16)).decode()
        fields = {"Host": f"127.0.0.1:{port}", "Upgrade": "websocket", "Connection": "Upgrade",
                  "Sec-WebSocket-Version": "13", "Sec-WebSocket-Key": nonce, **headers}
        header_text = "".join(f"{key}: {value}\r\n" for key, value in fields.items())
        self.socket.sendall(f"GET {path} HTTP/1.1\r\n{header_text}\r\n".encode())
        status = self.reader.readline().split()
        require(len(status) > 1 and status[1] == b"101", "WebSocket upgrade refused")
        response = http.client.parse_headers(self.reader)
        accept = base64.b64encode(hashlib.sha1((nonce + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11").encode()).digest())
        require(response.get("Sec-WebSocket-Accept", "").encode() == accept, "WebSocket handshake mismatch")
        self.epoch = response.get("X-OwlSpace-Carrier-Epoch")

    def send(self, text, opcode=1):
        content = text.encode() if isinstance(text, str) else text
        mask = secrets.token_bytes(4)
        header = bytes([0x80 | opcode])
        if len(content) < 126:
            header += bytes([0x80 | len(content)])
        else:
            header += bytes([0xFE]) + struct.pack("!H", len(content))
        encoded = bytes(byte ^ mask[i % 4] for i, byte in enumerate(content))
        self.socket.sendall(header + mask + encoded)

    def read(self, count):
        data = self.reader.read(count)
        require(len(data) == count, "WebSocket disconnected")
        return data

    def receive_until(self, match, label):
        deadline = time.monotonic() + 12
        while True:
            remaining = deadline - time.monotonic()
            require(remaining > 0, label)
            self.socket.settimeout(remaining)
            op, size = self.read(2)
            require(op & 0xF0 == 0x80 and size < 128, "unexpected WebSocket framing")
            if size == 126:
                size, = struct.unpack("!H", self.read(2))
            require(size < 65535, "WebSocket frame exceeds fixture bound")
            message = self.read(size)
            if op == 0x89:
                self.send(message, opcode=10)
            else:
                require(op == 0x81, "WebSocket closed or returned a non-text frame")
                frame = "pong" if message == b"pong" else json.loads(message)
                if match(frame):
                    return frame

    def heartbeat(self):
        self.send("ping")
        self.receive_until(lambda frame: frame == "pong", "Gateway heartbeat did not return")


def compose(*args, capture=False):
    return subprocess.run(["docker", "compose", *args], check=True, text=True,
                          stdout=subprocess.PIPE if capture else None).stdout


def pg(query):
    return compose("exec", "-T", "postgres", "sh", "-ec",
                   'psql -X -v ON_ERROR_STOP=1 -U "$POSTGRES_USER" -d "$POSTGRES_DB" -Atc "$1"',
                   "sh", query, capture=True).strip()


def enroll(browser):
    grant = browser.api("POST", browser.org + "/machine-enrollments", 201, {
        "kind": "local_daemon", "workspace_ids": [browser.workspace],
    })
    machine = str(uuid4())
    body = json.dumps({"code": grant["code"], "organization_id": browser.organization,
                       "machine_id": machine, "installation_id": str(uuid4()), "name": "Rehearsal Machine"})
    status, _, data = exchange(browser.port, "POST", MACHINE + "/enrollments/redeem", body,
                               {"Content-Type": "application/json"})
    token = json.loads(expect(status, data, 201, "redeem Machine enrollment"))["credential"]
    group = next(g["group_id"] for g in browser.api("GET", browser.root + "/groups") if g["name"] == "default")
    browser.api("PUT", f"{browser.root}/groups/{group}/machines/{machine}", 204)
    agent = str(uuid4())
    browser.api("POST", f"{browser.root}/machines/{machine}/agents", 201, {
        "agent_id": agent, "name": "Rehearsal Agent", "permissions": ["read", "write", "dispatch"],
    })
    return machine, token, agent


def split(port, s3_port):
    browser = Browser(port)
    browser.api("GET", BROWSER + "/capabilities")
    browser.login(setup=True)
    file_path = upload(browser, s3_port)
    download(browser, file_path, s3_port)
    machine, token, agent = enroll(browser)
    board = browser.board()
    cards = f"{browser.root}/boards/{board['id']}/cards"
    cursor = browser.request("GET", cards)[0]["X-OwlSpace-Replay-Cursor"]
    core = compose("ps", "-q", "core", capture=True).strip()
    gateway = compose("ps", "-q", "gateway", capture=True).strip()
    migration_sql = "SELECT version || ':' || encode(checksum,'hex') || ':' || installed_on::text FROM _sqlx_migrations WHERE success ORDER BY version"
    migrations = pg(migration_sql)
    require(bool(migrations), "one-shot migration did not populate history")
    query = f"?workspace_id={browser.workspace}"
    with contextlib.ExitStack() as resources:
        browser_ws = WebSocket(resources, port, BROWSER + "/ws" + query,
                               {"Origin": browser.origin, "Cookie": browser.cookie})
        machine_ws = WebSocket(resources, port, MACHINE + "/ws" + query + "&generation=" + str(uuid4()),
                               {"Authorization": "Bearer " + token})
        require(machine_ws.epoch and int(machine_ws.epoch) > 0, "missing Machine carrier epoch")
        browser_ws.heartbeat()
        machine_ws.heartbeat()
        compose("stop", "core")
        status, _, _ = exchange(port, "GET", BROWSER + "/capabilities")
        require(status >= 500, "Gateway capabilities probe succeeded without Core")
        # With no Core serving, both probes must still round-trip through the same
        # sockets. HTTP application requests require ready Core capacity.
        browser_ws.heartbeat()
        machine_ws.heartbeat()
        compose("up", "-d", "--wait", "--no-deps", "--force-recreate", "core")
        require(core != compose("ps", "-q", "core", capture=True).strip(), "Core container was not replaced")
        require(gateway == compose("ps", "-q", "gateway", capture=True).strip(), "Gateway container changed")
        require(pg(migration_sql) == migrations, "Core replacement changed migration history")
        browser.api("GET", BROWSER + "/capabilities")
        browser_ws.heartbeat()
        machine_ws.heartbeat()
        card = browser.card(board, "Card after Core replacement")
        replay = browser.api("GET", f"{browser.root}/events?cursor={quote(cursor, safe='')}")
        event = next(e for e in replay["events"] if e["resource_id"] == card["id"] and e["event_type"] == "card.created")
        browser_ws.receive_until(lambda f: isinstance(f, dict) and f.get("seq", 0) >= event["seq"],
                                 "Browser missed post-replacement Card invalidation")
        path = f"{browser.root}/cards/{card['card_number']}"
        columns = browser.api("GET", f"{browser.root}/boards/{board['id']}/columns")
        backlog = next(c for c in columns if c["id"] == card["column_id"])
        ready = next(c for c in columns if c["category"] == "ready" and c["is_default_for_category"])
        moved = browser.api("POST", path + "/moves", data={
            "expected_revision": card["revision"], "position": 10,
            "from": {"board_id": board["id"], "column_id": backlog["id"],
                     "expected_board_revision": board["revision"], "expected_column_revision": backlog["revision"]},
            "to": {"board_id": board["id"], "column_id": ready["id"],
                   "expected_board_revision": board["revision"], "expected_column_revision": ready["revision"]},
        })
        delivery = browser.api("POST", path + "/dispatch", data={
            "expected_revision": moved["revision"], "target_agent_id": agent,
        })["delivery_id"]
        require(bool(delivery), "post-replacement Card did not create a delivery")
        wakeup = machine_ws.receive_until(lambda f: isinstance(f, dict) and f.get("type") == "wakeup"
                                          and f.get("delivery_id") == delivery, "Machine missed delivery wakeup")
        require(wakeup["machine_id"] == machine and wakeup["target_agent_id"] == agent, "wakeup target differs")
        machine_ws.send(json.dumps({"type": "receipt", "delivery_id": delivery,
                                    "attempt_generation": wakeup["attempt_generation"]}))
        wait_until(lambda: pg(f"SELECT state FROM deliveries WHERE id = '{delivery}'") == "receipted",
                   "Core did not durably accept the Machine delivery receipt")
        machine_ws.heartbeat()
        browser_ws.heartbeat()
    download(browser, file_path, s3_port)
    print("B: presigned S3 PUT/GET, unchanged migration history, surviving Browser/Machine sockets, "
          "Card invalidation, incremental replay, and post-replacement wakeup verified", flush=True)


def main():
    command, *args = sys.argv[1:]
    if command == "connector-fixture":
        http.server.ThreadingHTTPServer(("0.0.0.0", 8000), ConnectorFixture).serve_forever()
    elif command == "s3-bucket":
        create_s3_bucket(int(args[0]))
    elif command == "local-write":
        local_write(int(args[0]), args[1])
    elif command == "local-verify":
        local_verify(int(args[0]), args[1])
    elif command == "split":
        split(int(args[0]), int(args[1]))
    else:
        raise RehearsalError("unknown rehearsal command")


if __name__ == "__main__":
    try:
        main()
    except (Exception, KeyboardInterrupt) as error:
        # Never include request/response excerpts, URL values, or traceback locals.
        if isinstance(error, RehearsalError):
            print(str(error), file=sys.stderr)
        else:
            traceback = error.__traceback__
            while traceback and traceback.tb_next:
                traceback = traceback.tb_next
            location = f" at line {traceback.tb_lineno}" if traceback else ""
            print(f"Rehearsal failed: {type(error).__name__}{location}", file=sys.stderr)
        sys.exit(1)
