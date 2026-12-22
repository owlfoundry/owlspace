# OwlSpace Cloudflare Gateway

Import `createOwlSpaceWorker` from `src/index.ts` and compose its `fetch` handler behind your public edge routes. Forward scheduled Worker events to its `scheduled` handler for Core maintenance. Export the Durable Object classes from your Worker entrypoint and configure these bindings:

| Binding          | Class                |
| ---------------- | -------------------- |
| `WORKSPACE_HUB`  | `WorkspaceHubDO`     |
| `CORE_SCHEDULER` | `CoreSchedulerDO`    |
| `CORE_APP`       | `CoreAppContainerDO` |

Set `INTERNAL_SHARED_SECRET` as a secret binding shared with Core. Configure `CORE_APP` with a Core container image and pass its database, authentication, public origin, and callback settings through `CORE_CONTAINER_ENV`. The container adapter runs Core on port 8080 with external scheduling. To use an existing private Core pool instead, set `CORE_ORIGIN` and omit `CORE_APP`.

For Containers, re-export `CoreWake` from the composition root and enable `ctx.exports` (compatibility date `2025-11-17` or later). Core-side code can send `POST http://core-wake.internal/wake` with `Content-Type: application/json` and `{"deadline": <Unix milliseconds>}` after a background write commits. The private loopback keeps the sending replica active and only advances the scheduler alarm to an earlier deadline. Do not route public requests to `CoreWake`.

Mount `GatewayControlEntrypoint` or the factory's `privateFetch` handler on private ingress and point Core's trusted `OWLSPACE_GATEWAY_URL` at that ingress. The public handler rejects all `/internal/*` traffic. The private handler accepts only authenticated WebSocket pushes and kicks.

Run `make gateway-contract-test` from the repository root to exercise both adapters against the same controllable Core fixture. Wrangler runs the real Hub and Scheduler Durable Objects locally; this fixture does not start a hosted Core container.
