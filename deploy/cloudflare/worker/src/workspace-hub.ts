import { DurableObject } from "cloudflare:workers";

import type { components } from "./generated/internal-api";
import { authenticated, internalClient } from "./transport";
import type { GatewayEnv } from "./transport";

type Carrier = components["schemas"]["WsCarrier"];
type Auth = components["schemas"]["WsAuthRequest"];
type Event = components["schemas"]["WsEvent"];
type Push = components["schemas"]["GatewayPushRequest"];
type Unavailable = components["schemas"]["GatewayUnavailableReason"];

type Attachment = { carrier: Carrier; state: "pending" | "open" | "closing" };
const BROWSER_TAG = "browser";
const MAX_ATTACHMENT = 2 * 1024;
const MAX_FRAME = 16 * 1024;
const MAX_PENDING_FRAMES = 8;

// Match the UUID forms accepted by Core and forward the canonical representation.
export function parseUuid(value: unknown): string | null {
  if (typeof value !== "string") return null;
  let uuid = value;
  if (/^[a-f0-9]{32}$/i.test(value)) {
    uuid = `${value.slice(0, 8)}-${value.slice(8, 12)}-${value.slice(12, 16)}-${value.slice(16, 20)}-${value.slice(20)}`;
  } else if (value.startsWith("urn:uuid:") && value.length === 45) {
    uuid = value.slice(9);
  } else if (
    value.startsWith("{") &&
    value.endsWith("}") &&
    value.length === 38
  ) {
    uuid = value.slice(1, -1);
  }
  return uuid.length === 36 &&
    /^[a-f0-9]{8}(-[a-f0-9]{4}){3}-[a-f0-9]{12}$/i.test(uuid)
    ? uuid.toLowerCase()
    : null;
}

function isInteger(value: unknown): value is number {
  return typeof value === "number" && Number.isSafeInteger(value);
}

function parseMachineFrame(
  raw: unknown,
): components["schemas"]["MachineWsFrame"] | null {
  if (raw === null || typeof raw !== "object" || Array.isArray(raw))
    return null;
  const frame = raw as Record<string, unknown>;
  if (frame.type === "binding_ack") {
    return isInteger(frame.binding_version)
      ? { type: frame.type, binding_version: frame.binding_version }
      : null;
  }
  if (frame.type !== "receipt" && frame.type !== "not_accepted") return null;
  const delivery_id = parseUuid(frame.delivery_id);
  const { attempt_generation } = frame;
  if (delivery_id === null || !isInteger(attempt_generation)) return null;
  const fields = { delivery_id, attempt_generation };
  if (frame.type === "receipt") return { type: frame.type, ...fields };

  const { reason, folders_revision } = frame;
  if (!isInteger(folders_revision) || folders_revision < 0) return null;
  const blocker_delivery_id = parseUuid(frame.blocker_delivery_id);
  const blocker_claim_generation = parseUuid(frame.blocker_claim_generation);
  if (
    (frame.blocker_delivery_id != null && blocker_delivery_id === null) ||
    (frame.blocker_claim_generation != null &&
      blocker_claim_generation === null)
  )
    return null;
  if (reason === "deferred") {
    return blocker_delivery_id && blocker_claim_generation
      ? {
          type: frame.type,
          ...fields,
          folders_revision,
          reason,
          blocker_delivery_id,
          blocker_claim_generation,
        }
      : null;
  }
  return !blocker_delivery_id &&
    !blocker_claim_generation &&
    (reason === "capacity" ||
      reason === "draining" ||
      reason === "incompatible" ||
      reason === "folders_unavailable" ||
      reason === "multi_root_unsupported")
    ? {
        type: frame.type,
        ...fields,
        folders_revision,
        reason,
        ...(reason === "incompatible" && frame.confirmed_incompatible === true
          ? { confirmed_incompatible: true }
          : {}),
      }
    : null;
}

function metadata(socket: WebSocket): Attachment | null {
  return socket.deserializeAttachment() as Attachment | null;
}

function tag(carrier: Carrier): string {
  return carrier.kind === "machine"
    ? `machine:${carrier.machine_id}`
    : `browser:${carrier.principal_id}`;
}

function matches(left: Carrier, right: Carrier): boolean {
  return (
    left.kind === right.kind &&
    left.workspace_id === right.workspace_id &&
    left.machine_id === right.machine_id &&
    left.principal_id === right.principal_id &&
    left.epoch === right.epoch
  );
}

function unavailable(reason: Unavailable): Response {
  return Response.json(
    { reason },
    { status: reason === "pending_open" ? 503 : 410 },
  );
}

export class WorkspaceHubDO extends DurableObject<GatewayEnv> {
  // Hibernation attachments and tags are the sole routing index. The hub writes no storage.
  private readonly client;
  private readonly maxBrowsers: number | undefined;
  private inFlightBrowserAuths = 0;
  private readonly opening = new Map<
    number,
    { opened: Promise<void>; waiting: number }
  >();

  constructor(ctx: DurableObjectState, env: GatewayEnv) {
    super(ctx, env);
    const configured = env.MAX_BROWSER_WS_PER_WORKSPACE?.trim();
    if (configured) {
      const limit = Number(configured);
      if (!/^\d+$/.test(configured) || !Number.isSafeInteger(limit)) {
        throw new Error(
          "MAX_BROWSER_WS_PER_WORKSPACE must be a nonnegative integer",
        );
      }
      this.maxBrowsers = limit;
    }
    this.client = internalClient(env, (work) => ctx.waitUntil(work));
    ctx.setWebSocketAutoResponse(
      new WebSocketRequestResponsePair("ping", "pong"),
    );
  }

  async fetch(request: Request): Promise<Response> {
    const url = new URL(request.url);
    if (
      url.pathname === "/internal/ws/push" ||
      url.pathname === "/internal/ws/kick"
    ) {
      if (!authenticated(request, this.env))
        return new Response(null, { status: 401 });
      const input = (await request.json().catch(() => null)) as
        Push | Carrier | null;
      const workspace = parseUuid(input?.workspace_id);
      if (
        input === null ||
        workspace === null ||
        workspace !== this.ctx.id.name
      )
        return new Response(null, { status: 400 });
      input.workspace_id = workspace;
      return url.pathname.endsWith("push")
        ? this.push(input as Push)
        : this.kick(input as Carrier);
    }
    if (
      request.method !== "GET" ||
      request.headers.get("upgrade")?.toLowerCase() !== "websocket"
    ) {
      return new Response(null, { status: 426 });
    }
    const workspace = parseUuid(url.searchParams.get("workspace_id"));
    if (workspace === null || workspace !== this.ctx.id.name)
      return new Response(null, { status: 400 });
    const headers = new Headers();
    let auth: Auth;
    if (url.pathname === "/api/browser/ws") {
      for (const name of ["origin", "cookie"]) {
        const value = request.headers.get(name);
        if (value !== null) headers.set(name, value);
      }
      auth = { kind: "browser", workspace_id: workspace };
    } else if (url.pathname === "/api/machine/ws") {
      const generation = url.searchParams.get("generation");
      const token = /^Bearer ([^\s,]+)$/i.exec(
        request.headers.get("authorization") ?? "",
      )?.[1];
      if (!token) return new Response(null, { status: 401 });
      if (!generation) return new Response(null, { status: 400 });
      auth = { kind: "machine", workspace_id: workspace, generation, token };
    } else {
      return new Response(null, { status: 404 });
    }
    if (auth.kind !== "browser" || this.maxBrowsers === undefined) {
      return this.upgrade(auth, headers, workspace);
    }
    const tagged = new Set(this.ctx.getWebSockets(BROWSER_TAG));
    const browsers = this.ctx
      .getWebSockets()
      .filter(
        (socket) =>
          socket.readyState === WebSocket.OPEN &&
          (tagged.has(socket) || metadata(socket)?.carrier.kind === "browser"),
      ).length;
    if (browsers + this.inFlightBrowserAuths >= this.maxBrowsers) {
      return new Response(null, {
        status: 503,
        headers: { "Retry-After": "1" },
      });
    }
    this.inFlightBrowserAuths++;
    try {
      return await this.upgrade(auth, headers, workspace);
    } finally {
      this.inFlightBrowserAuths--;
    }
  }

  private async upgrade(
    auth: Auth,
    headers: Headers,
    workspace: string,
  ): Promise<Response> {
    const result = await this.client.auth(auth, headers);
    if (!result.response.ok)
      return new Response(null, { status: result.response.status });
    const carrier = result.data;
    if (
      !carrier ||
      parseUuid(carrier.workspace_id) !== workspace ||
      carrier.kind !== auth.kind ||
      !Number.isSafeInteger(carrier.epoch) ||
      carrier.epoch <= 0 ||
      typeof carrier.principal_id !== "string" ||
      !carrier.principal_id ||
      (carrier.kind === "machine"
        ? typeof carrier.machine_id !== "string"
        : carrier.machine_id !== undefined)
    ) {
      return new Response(null, { status: 502 });
    }
    carrier.workspace_id = workspace;
    const attachment: Attachment = { carrier, state: "pending" };
    if (
      new TextEncoder().encode(JSON.stringify(attachment)).length >=
        MAX_ATTACHMENT ||
      tag(carrier).length > 256
    ) {
      return new Response(null, { status: 502 });
    }
    const pair = new WebSocketPair();
    const tags = [tag(carrier)];
    if (carrier.kind === "browser") tags.push(BROWSER_TAG);
    this.ctx.acceptWebSocket(pair[1], tags);
    pair[1].serializeAttachment(attachment);
    const opened = this.open(pair[1], carrier).finally(() => {
      this.opening.delete(carrier.epoch);
    });
    this.opening.set(carrier.epoch, { opened, waiting: 0 });
    this.ctx.waitUntil(opened);
    const upgradeHeaders = new Headers();
    if (carrier.kind === "machine") {
      upgradeHeaders.set("X-OwlSpace-Carrier-Epoch", String(carrier.epoch));
    }
    return new Response(null, {
      status: 101,
      webSocket: pair[0],
      headers: upgradeHeaders,
    });
  }

  private async open(socket: WebSocket, carrier: Carrier): Promise<void> {
    const status = await this.forward(carrier, { type: "ws_open" });
    if (
      metadata(socket)?.state !== "pending" ||
      socket.readyState !== WebSocket.OPEN
    )
      return;
    if (status < 200 || status >= 300) {
      this.close(socket, carrier);
      return;
    }
    socket.serializeAttachment({ carrier, state: "open" } satisfies Attachment);
  }

  private push(input: Push): Response {
    let delivered = 0;
    let pending = false;
    let stale = false;
    if (input.kind === "machine") {
      const sockets = this.ctx.getWebSockets(`machine:${input.machine_id}`);
      const frame = JSON.stringify(input.frame);
      if (
        sockets.some((socket) => {
          const attached = metadata(socket);
          return (
            attached?.state === "open" && attached.carrier.epoch > input.epoch
          );
        })
      )
        return unavailable("epoch_mismatch");
      for (const socket of sockets) {
        const attached = metadata(socket);
        if (!attached || attached.state === "closing") continue;
        if (attached.carrier.epoch !== input.epoch) stale = true;
        else if (attached.state === "pending") pending = true;
        else if (this.send(socket, frame)) delivered++;
      }
    } else if (
      input.kind === "browser" &&
      Array.isArray(input.member_ids) &&
      Array.isArray(input.epochs) &&
      input.epochs.length > 0 &&
      input.epochs.every(Number.isInteger) &&
      input.hint
    ) {
      if (input.hint.scope === "inbox" && input.hint.seq != null)
        return new Response(null, { status: 400 });
      const frame = JSON.stringify(
        input.hint.scope === "inbox" ? { scope: "inbox" } : input.hint,
      );
      const epochs = new Set(input.epochs);
      for (const member of new Set(input.member_ids)) {
        for (const socket of this.ctx.getWebSockets(`browser:${member}`)) {
          const attached = metadata(socket);
          if (!attached || !epochs.has(attached.carrier.epoch)) continue;
          if (attached.state === "pending") pending = true;
          else if (attached.state === "open" && this.send(socket, frame))
            delivered++;
        }
      }
    } else {
      return new Response(null, { status: 400 });
    }
    if (delivered) return Response.json({ delivered });
    return unavailable(
      pending ? "pending_open" : stale ? "epoch_mismatch" : "not_connected",
    );
  }

  private kick(carrier: Carrier): Response {
    let delivered = 0;
    for (const socket of this.ctx.getWebSockets(tag(carrier))) {
      const attached = metadata(socket);
      if (
        attached &&
        attached.state !== "closing" &&
        matches(attached.carrier, carrier)
      ) {
        this.close(socket, carrier);
        delivered++;
      }
    }
    return Response.json({ delivered });
  }

  private send(socket: WebSocket, frame: string): boolean {
    if (socket.readyState !== WebSocket.OPEN) return false;
    try {
      socket.send(frame);
      return true;
    } catch {
      return false;
    }
  }

  private close(socket: WebSocket, carrier: Carrier): void {
    socket.serializeAttachment({
      carrier,
      state: "closing",
    } satisfies Attachment);
    if (socket.readyState === WebSocket.OPEN)
      socket.close(1008, "Carrier no longer active");
  }

  private async forward(carrier: Carrier, event: Event): Promise<number> {
    try {
      const response = await this.client.event({ carrier, event });
      return response.response.status;
    } catch {
      return 503;
    }
  }

  async webSocketMessage(
    socket: WebSocket,
    message: string | ArrayBuffer,
  ): Promise<void> {
    const initial = metadata(socket);
    if (
      initial?.carrier.kind !== "machine" ||
      initial.state === "closing" ||
      typeof message !== "string" ||
      message === "ping" ||
      new TextEncoder().encode(message).length > MAX_FRAME
    )
      return;
    let frame: components["schemas"]["MachineWsFrame"] | null;
    try {
      frame = parseMachineFrame(JSON.parse(message) as unknown);
    } catch {
      return;
    }
    if (frame === null) return;
    if (initial.state === "pending") {
      const opening = this.opening.get(initial.carrier.epoch);
      if (!opening || opening.waiting >= MAX_PENDING_FRAMES) return;
      opening.waiting++;
      await opening.opened;
    }
    const attached = metadata(socket);
    if (attached?.state !== "open" || socket.readyState !== WebSocket.OPEN)
      return;
    const status = await this.forward(attached.carrier, {
      type: "machine_frame",
      frame,
    });
    if (status === 401 || status === 410) this.close(socket, attached.carrier);
  }

  async webSocketClose(socket: WebSocket): Promise<void> {
    const attached = metadata(socket);
    if (attached) await this.forward(attached.carrier, { type: "ws_closed" });
  }

  async webSocketError(socket: WebSocket): Promise<void> {
    const attached = metadata(socket);
    if (attached) {
      this.close(socket, attached.carrier);
      await this.forward(attached.carrier, { type: "ws_closed" });
    }
  }
}
