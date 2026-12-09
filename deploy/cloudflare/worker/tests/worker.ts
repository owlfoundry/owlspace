import {
  CoreSchedulerDO,
  WorkspaceHubDO,
  createOwlSpaceWorker,
} from "../src/index";
import type { GatewayEnv } from "../src/index";

class TestScheduler extends CoreSchedulerDO {
  observedDeadline() {
    return this.ctx.storage.getAlarm();
  }
}

type TestEnv = GatewayEnv & {
  CORE_SCHEDULER: DurableObjectNamespace<TestScheduler>;
};
const app = createOwlSpaceWorker();
export { WorkspaceHubDO, TestScheduler };

export default {
  fetch(request: Request, env: TestEnv, ctx: ExecutionContext) {
    const { pathname, searchParams } = new URL(request.url);
    if (pathname.startsWith("/__fixture/private/")) {
      const url = new URL(request.url);
      url.pathname = pathname.replace("/__fixture/private", "");
      return app.privateFetch(new Request(url, request), env);
    }
    if (pathname === "/__fixture/alarm") {
      const scheduler = env.CORE_SCHEDULER.get(
        env.CORE_SCHEDULER.idFromName("core-jobs"),
      );
      if (request.method === "POST") {
        return scheduler
          .armEarlier(Number(searchParams.get("at")))
          .then(() => new Response(null, { status: 204 }));
      }
      return scheduler.observedDeadline().then((value) => Response.json(value));
    }
    return app.fetch(request, env, ctx);
  },
  scheduled: app.scheduled,
};
