# 10. PWA, operations, and tech stack

## Embedded installable PWA

`crates/owlspace-server/web` builds the PWA with React 19, strict TypeScript, Tailwind CSS 4, Vite 8, TanStack Query 5, and Browser API bindings from `openapi-typescript` and `openapi-fetch`. Serve a Web App Manifest, icons, and a same-origin Service Worker for installation as an app. The browser UI remains available without installation.

| Surface              | Responsibility                                                                                                          |
| -------------------- | ----------------------------------------------------------------------------------------------------------------------- |
| Kanban               | Custom Columns, dependencies, assignment, handoffs, Blocking Gates, and Card content version history, diff, and restore |
| Schedules & Triggers | Manage time-based and event-based automation, inspect run outcomes, and approve automation when policy requires it      |
| Fleet                | Groups, scheduling instructions, available runtimes, enrollment, and Machine presence                                   |
| Space Files          | Browse, upload, and download authorized versions                                                                        |
| Notifications        | In-app inbox, unread board badges, and opt-in Web Push                                                                  |

Discover optional hosted capabilities through the Browser API. Render only extension surfaces the deployment advertises; self-host users see the core features without locked hosted controls.

The Browser WS connects to the Thin WS Gateway and carries only invalidation ticks. Refetch authorized data after reconnect and on focus; notifications and changes are durable in the Core even when no Browser socket is open. Web Push augments the inbox when the browser supports it and the human opts in.

Cache fingerprinted public assets and a public offline shell only; never cache authenticated routes, credentials, or file bytes in the Service Worker. Clear in-memory query state on account change and logout. The offline UI does not queue mutations or gates. Embed `web/dist` with `rust-embed` 8, validate an exact SHA-256 manifest in `build.rs` and at startup, and fail on mismatch. Fingerprinted assets are immutable; HTML, manifest, and worker entry revalidate or use `no-store`. Enforce same-origin script, style, worker, and connect CSP; deny inline script/style, framing, and object embeds. Bundle public assets locally.

## Hosted and self-hosted operations

- **Cloudflare Gateway:** `WorkspaceHubDO` is a TypeScript transport adapter under `deploy/cloudflare/worker/`. Route with `idFromName(workspace_id)`. Use `ctx.acceptWebSocket(ws, tags)` with `machine:{machine_id}` and `browser:{member_id}` and `ws.serializeAttachment(metadata)` with a less-than-2-KiB per-socket budget. Re-serialize when admission changes from pending to open; after hibernation, recover routing state with `ctx.getWebSockets()` and `ws.deserializeAttachment()`. Install `ctx.setWebSocketAutoResponse(new WebSocketRequestResponsePair("ping", "pong"))`. The hub uses no Durable Object SQLite or KV and has no database connection. Idle eligible hubs hibernate; static ping/pong does not wake the hub or Core. Each hub has a 32,768-connection platform ceiling, which bounds socket count separately from throughput capacity.
- **Cloudflare Core:** Route HTTP across a stateless `CoreAppContainerDO` pool. `idFromName(workspace_id)` is for the hub only; Core replicas are shared across Workspaces. Each replica runs `owlspace-server --mode core` and accepts no long-lived client sockets. Keep the hub binding stable through Core-only releases. Warm and verify replacement capacity, shift HTTP routing, and drain in-flight requests. Idle Core replicas can scale to zero independently of open Browser and Machine sockets. Use managed PostgreSQL and R2; the container disk is disposable.
- **Self-host:** Run the same Rust binary and image in two containers with `--mode gateway` and `--mode core`, plus PostgreSQL and S3/MinIO. The Rust Gateway uses an in-memory socket map and local ping/pong. No Node.js or `workerd` runs in these images. `--mode all` combines adapters for development or simple installs. A production Core rollout keeps the Gateway online while replacement capacity becomes ready. Gateway releases or failures trigger client reconnect and replay, whereas Core-only rollouts keep client sockets attached.

The production target is zero-downtime Core-only rollouts without dropping Gateway sockets, in both topologies. Use compatible database and internal contract changes across rolling deployments; apply expand/contract migrations before retiring the prior Core. Readiness covers schema and required serving dependencies. Validate Core replacement under live sockets, failed pushes, worker recovery after scale-to-zero, and the shared contract against both gateways. Track event lag, delivery age, dead letters, Guard trips, socket failures, and notification outcomes without logging secrets or payloads.

## Demand-driven scheduling and hibernation

Wake the Core for requests, committed work deadlines, and low-frequency maintenance (default every 6 hours). This design supports idle scale-to-zero without high-frequency polling; deployments choose capacity and inactivity tuning.

- **Hot path:** A mutating request wakes or uses a Core replica. After commit, signal the in-process `DrainWorker` to dispatch immediately: WS invalidations through the Gateway (`WorkspaceHubDO` on hosted), Agent wakeups, stateless VAPID Web Push POSTs, and webhooks. Durable intents and attempts stay in PostgreSQL so losing a process does not lose the work.
- **Cold path:** `owlspace-server` wires the same PostgreSQL-backed [`run_due_jobs()` and `run_maintenance()`](08-storage-and-migrations.md#recovery-and-retention) contracts at process startup. The scheduler mode selects timer ownership while keeping business logic identical and free of Cloudflare environment branches.

| Scheduler mode                             | Timer owner                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                 |
| ------------------------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `--scheduler internal` (self-host default) | A Tokio loop checks due work at startup, sleeps until `next_wake_at` (or waits for local `Notify` when none exists), and wakes early on `Notify` after commits that create or advance a deadline. Multi-replica deployments cap the wait to detect writes committed on another replica. A separate maintenance loop runs `run_maintenance()` on `--maintenance-interval` (default `6h`; set to disable when driven externally via [`POST /internal/v1/jobs/maintenance`](09-http-ws-cli-and-mcp-contracts.md#shared-gatewaycore-contract)). |
| `--scheduler external` (Cloudflare hosted) | Disable the Core timer loops. `CoreSchedulerDO.alarm()` calls [`POST /internal/v1/jobs/tick`](09-http-ws-cli-and-mcp-contracts.md#shared-gatewaycore-contract) through the Core pool and submits the returned deadline (or bounded backoff on failure) through the earlier-only arm operation. A Cloudflare Cron Trigger (default `0 */6 * * *`) calls [`POST /internal/v1/jobs/maintenance`](09-http-ws-cli-and-mcp-contracts.md#shared-gatewaycore-contract) and arms `CoreSchedulerDO` earlier-only if `next_wake_at` is returned.       |

## Implementation selections

| Concern                               | Selection                                                               |
| ------------------------------------- | ----------------------------------------------------------------------- |
| Core, Rust Gateway, HTTP, and tracing | Rust, Tokio, Axum, Tower, `tower-http`, `tracing`                       |
| PostgreSQL and reviewed interfaces    | PostgreSQL 17, SQLx; Serde and `utoipa` in `owlspace-types`             |
| Clients and delivery transport        | `reqwest` over TLS, typed Tokio WebSockets, checked outbound egress     |
| Payloads                              | S3-compatible Rust adapter and persistent filesystem adapter            |
| CLI and local MCP                     | `clap`, platform service and credential adapters, optional `rmcp` stdio |

## Extension seams

`owlspace-server` builds as a Rust library with a thin binary entry point so hosted or commercial distributions depend on it as a crate without forking application logic. Commercial plans, payment workflows, and billing consoles live outside this repository.

- **`QuotaPolicy`:** Checks admission inside governing transactions and supplies effective limits: active seats, active Agents, Machines, Workspace and Organization storage, single-file size, rolling `max_versions_per_card`, optional `version_retention_days`, `max_active_schedules`, `min_schedule_interval_seconds`, `max_active_event_triggers`, and optional `manage_url`. Self-host uses local configuration; wrappers supply effective policy through the same seam. Policies cannot weaken authority, privacy, or the Loop & Budget Guard.

- **`UsageSink`:** Consumes committed metering events for storage deltas, file egress, deliveries, schedule runs, and trigger runs out of band without locking operational tables. The open-source server ships a no-op default.

- **`ExtensionRoutes`:** Lets a wrapper binary mount deployment-specific HTTP routes alongside Core routers without modifying open-source handlers.

- **`ManagedAgentExecutor`:** Lets a wrapper deliver wakeups for its own registered `managed_service` Agents to an in-process or private remote runtime. The seam carries the standard delivery and execution contract: the Core retains authorization, audit attribution, Loop & Budget Guard, receipt deduplication, and claim and run fences. The wrapper claims as the target Agent and uses its scoped execution context for actions. By default, `DrainWorker` delivers every `local_daemon` and external `managed_service` wakeup over Gateway WS.

Return to the [specification index](README.md).
