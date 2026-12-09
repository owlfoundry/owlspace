import { DurableObject } from "cloudflare:workers";

import type { GatewayEnv } from "./transport";

const PORT = 8080;
const IDLE_MS = 120_000;
const STARTUP_MS = 25_000;

/** A replaceable Core replica. No Durable Object storage or Workspace affinity. */
export class CoreAppContainerDO extends DurableObject<GatewayEnv> {
  private starting: Promise<void> | undefined;
  private ready = false;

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
    if (!container.running) {
      const image = this.env.CORE_CONTAINER_IMAGE ?? container.images.base;
      if (!image) throw new Error("Core container image not configured");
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
    const deadline = Date.now() + STARTUP_MS;
    while (Date.now() < deadline) {
      try {
        const response = await backend.fetch("http://container/readyz", {
          signal: AbortSignal.timeout(1000),
        });
        await response.body?.cancel();
        if (response.ok) {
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
