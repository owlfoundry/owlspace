import { DurableObject, WorkerEntrypoint } from "cloudflare:workers";

import { arm, type GatewayEnv, withCoreBudget } from "./transport";

const PORT = 8080;
const IDLE_MS = 120_000;
const STARTUP_MS = 25_000;
const READINESS_PROBE_MS = 5_000;
const WAKE_HOST = "core-wake.internal";
const WAKE_PATH = "/wake";
const WAKE_BODY_BYTES = 256;

type WakeProps = { id: string };
type WakeExports = { CoreWake(_options: { props: WakeProps }): Fetcher };

/** A replaceable Core replica. No Durable Object storage or Workspace affinity. */
export class CoreAppContainerDO extends DurableObject<GatewayEnv> {
  private starting: Promise<void> | undefined;
  private ready = false;

  constructor(ctx: DurableObjectState, env: GatewayEnv) {
    super(ctx, env);
    const container = ctx.container;
    if (container?.running) {
      void ctx.blockConcurrencyWhile(async () => {
        await this.interceptWake(container);
        await container.setInactivityTimeout(IDLE_MS);
      });
    }
  }

  /** The replica-bound RPC itself is activity. It never boots a stopped Core. */
  keepAlive(): boolean {
    return this.ctx.container?.running ?? false;
  }

  private interceptWake(container: Container): Promise<void> {
    // The composition root must re-export CoreWake for ctx.exports loopback.
    const entrypoints = this.ctx.exports as Cloudflare.Exports & WakeExports;
    return container.interceptOutboundHttp(
      WAKE_HOST,
      entrypoints.CoreWake({ props: { id: this.ctx.id.toString() } }),
    );
  }

  async fetch(request: Request): Promise<Response> {
    const container = this.ctx.container;
    if (!container) return new Response(null, { status: 503 });
    try {
      if (!this.ready || !container.running) {
        this.starting ??= this.start(container).finally(() => {
          this.starting = undefined;
        });
        await this.starting;
      }
      const input = new URL(request.url);
      const url = new URL("http://container");
      url.pathname = input.pathname;
      url.search = input.search;
      const forwarded = new Request(url, request);
      forwarded.headers.delete("host");
      return await container.getTcpPort(PORT).fetch(forwarded);
    } catch {
      // Do not replay uncertain requests. The Gateway arms a fallback wake for mutations.
      this.ready = false;
      return new Response(null, { status: 503 });
    }
  }

  private async start(container: Container): Promise<void> {
    const deadline = Date.now() + STARTUP_MS;
    await withCoreBudget(STARTUP_MS, (signal) =>
      this.waitUntilReady(container, deadline, signal),
    );
  }

  private async waitUntilReady(
    container: Container,
    deadline: number,
    signal: AbortSignal,
  ): Promise<void> {
    if (!container.running) {
      const image = this.env.CORE_CONTAINER_IMAGE ?? container.images.base;
      if (!image) throw new Error("Core container image not configured");
      await this.interceptWake(container);
      signal.throwIfAborted();
      container.start({
        image,
        enableInternet: true,
        env: {
          ...this.env.CORE_CONTAINER_ENV,
          OWLSPACE_MODE: "core",
          OWLSPACE_SCHEDULER: "external",
          OWLSPACE_BIND: `0.0.0.0:${PORT}`,
          OWLSPACE_INTERNAL_SHARED_SECRET: this.env.INTERNAL_SHARED_SECRET,
        },
      });
    }
    await container.setInactivityTimeout(IDLE_MS);
    const backend = container.getTcpPort(PORT);
    while (!signal.aborted && Date.now() < deadline) {
      try {
        const ready = await withCoreBudget(
          Math.min(READINESS_PROBE_MS, deadline - Date.now()),
          async (probe) => {
            const response = await backend.fetch("http://container/readyz", {
              signal: AbortSignal.any([signal, probe]),
            });
            await response.body?.cancel();
            return response.ok;
          },
        );
        signal.throwIfAborted();
        if (ready) {
          this.ready = true;
          return;
        }
      } catch {
        // Starting a replica does not mean its HTTP server is listening yet.
      }
      await scheduler.wait(200);
    }
    throw new Error("Core container was not ready before the startup deadline");
  }
}

/** Private loopback binding for post-commit scheduler hints from a Core replica. */
export class CoreWake extends WorkerEntrypoint<GatewayEnv, WakeProps> {
  async fetch(request: Request): Promise<Response> {
    const url = new URL(request.url);
    if (
      url.origin !== `http://${WAKE_HOST}` ||
      url.pathname !== WAKE_PATH ||
      url.search
    ) {
      return new Response(null, { status: 404 });
    }
    if (request.method !== "POST") {
      return new Response(null, { status: 405, headers: { allow: "POST" } });
    }
    if (
      request.headers.get("content-type") !== "application/json" ||
      !request.body
    ) {
      return new Response(null, { status: 415 });
    }
    const body = new Uint8Array(WAKE_BODY_BYTES);
    const reader = request.body.getReader();
    let bytes = 0;
    try {
      for (;;) {
        const { done, value } = await reader.read();
        if (done) break;
        if (bytes + value.byteLength > WAKE_BODY_BYTES) {
          await reader.cancel();
          return new Response(null, { status: 413 });
        }
        body.set(value, bytes);
        bytes += value.byteLength;
      }
    } catch {
      return new Response(null, { status: 400 });
    } finally {
      reader.releaseLock();
    }
    const deadline = wakeDeadline(body.subarray(0, bytes));
    if (deadline === null) return new Response(null, { status: 400 });

    const app = this.env.CORE_APP;
    if (!app) return new Response(null, { status: 503 });
    const replica = app.get(app.idFromString(this.ctx.props.id));
    await Promise.all([replica.keepAlive(), arm(this.env, deadline)]);
    return new Response(null, { status: 204 });
  }
}

function wakeDeadline(body: Uint8Array): number | null {
  try {
    const { deadline }: { deadline?: unknown } = JSON.parse(
      new TextDecoder("utf-8", { fatal: true, ignoreBOM: true }).decode(body),
    );
    return typeof deadline === "number" &&
      Number.isSafeInteger(deadline) &&
      deadline > 0 &&
      deadline <= 8.64e15
      ? deadline
      : null;
  } catch {
    return null;
  }
}
