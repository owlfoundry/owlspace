import {
  CoreSchedulerDO,
  WorkspaceHubDO as GatewayHub,
  createOwlSpaceWorker,
} from "../src/index";
import type { GatewayEnv } from "../src/index";

class WorkspaceHubDO extends GatewayHub {
  private readonly instance = crypto.randomUUID();

  override async fetch(request: Request): Promise<Response> {
    if (new URL(request.url).pathname !== "/__fixture/legacy-browser")
      return super.fetch(request);

    const pair = new WebSocketPair();
    // This is the pre-limit hibernation attachment and per-principal tag format.
    this.ctx.acceptWebSocket(pair[1], ["browser:legacy"]);
    pair[1].serializeAttachment({
      carrier: {
        kind: "browser",
        workspace_id: this.ctx.id.name,
        principal_id: "legacy",
        epoch: 10000,
      },
      state: "open",
    });
    return new Response(null, {
      status: 101,
      webSocket: pair[0],
      headers: { "X-Fixture-Hub-Instance": this.instance },
    });
  }

  override async webSocketMessage(
    socket: WebSocket,
    message: string | ArrayBuffer,
  ) {
    if (message === "fixture:hub-instance") {
      socket.send(this.instance);
      return;
    }
    const handling = super.webSocketMessage(socket, message);
    let frame: unknown;
    if (typeof message === "string") {
      try {
        frame = JSON.parse(message);
      } catch {
        // The real handler owns malformed frame behavior.
      }
    }
    if (
      frame !== null &&
      typeof frame === "object" &&
      "type" in frame &&
      frame.type === "binding_ack" &&
      "binding_version" in frame &&
      frame.binding_version === 7
    ) {
      // Workerd's automatic pong bypasses this handler. Report entry on the same
      // socket while the real handler is waiting for Core to confirm the open.
      socket.send("fixture:ack-7-entered");
    }
    await handling;
  }
}

class TestScheduler extends CoreSchedulerDO {
  private completedAlarms = 0;
  private completedMaintenances = 0;

  async alarm() {
    await super.alarm();
    this.completedAlarms++;
  }

  completions() {
    return {
      alarms: this.completedAlarms,
      maintenance: this.completedMaintenances,
    };
  }

  markMaintenanceComplete() {
    this.completedMaintenances++;
  }

  observedDeadline() {
    return this.ctx.storage.getAlarm();
  }
}

type TestEnv = GatewayEnv & {
  CORE_SCHEDULER: DurableObjectNamespace<TestScheduler>;
  WORKSPACE_HUB: DurableObjectNamespace<WorkspaceHubDO>;
};
const app = createOwlSpaceWorker();
const fixtureScheduler = (env: TestEnv) =>
  env.CORE_SCHEDULER.get(env.CORE_SCHEDULER.idFromName("core-jobs"));
export { WorkspaceHubDO, TestScheduler };

export default {
  fetch(request: Request, env: TestEnv, ctx: ExecutionContext) {
    const { pathname, searchParams } = new URL(request.url);
    if (pathname === "/__fixture/legacy-browser") {
      const workspace = searchParams.get("workspace_id");
      if (!workspace) return new Response(null, { status: 400 });
      return env.WORKSPACE_HUB.get(
        env.WORKSPACE_HUB.idFromName(workspace),
      ).fetch(request);
    }
    if (pathname.startsWith("/__fixture/private/")) {
      const url = new URL(request.url);
      url.pathname = pathname.replace("/__fixture/private", "");
      return app.privateFetch(new Request(url, request), env);
    }
    if (
      pathname === "/__fixture/alarm" ||
      pathname === "/__fixture/scheduler-completions"
    ) {
      const scheduler = fixtureScheduler(env);
      if (pathname === "/__fixture/scheduler-completions") {
        return scheduler.completions().then(Response.json);
      }
      if (request.method === "POST") {
        return scheduler
          .armEarlier(Number(searchParams.get("at")))
          .then(() => new Response(null, { status: 204 }));
      }
      return scheduler.observedDeadline().then((value) => Response.json(value));
    }
    return app.fetch(request, env, ctx);
  },
  scheduled(event: ScheduledController, env: TestEnv, ctx: ExecutionContext) {
    app.scheduled(event, env, {
      ...ctx,
      waitUntil(promise) {
        ctx.waitUntil(
          promise.then(() => fixtureScheduler(env).markMaintenanceComplete()),
        );
      },
    });
  },
};
