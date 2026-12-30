# OwlSpace development standards

This guide sets engineering standards for the architecture in the [specification](spec/README.md). For setup and checks available in this checkout, see [CONTRIBUTING.md](CONTRIBUTING.md).

## Code quality and design

- Use domain terms consistently. Give each rule one owner and keep request handling, side effects, and resource lifetimes easy to trace.
- Organize code by feature. Put authorization and transaction orchestration in the use case so HTTP, scheduled work, and other adapters share the same rules. Prefer narrow types and direct calls over generic layers.
- Keep Axum handlers thin: extract typed input, call the owning use case, and map the outcome to the wire contract. Keep SQLx rows inside the persistence boundary.
- Use Tokio for asynchronous I/O. Give external calls explicit deadlines, bound retries, and handle cancellation at the owning boundary. Log stable event names and identifiers through `tracing`, without credentials or private payloads.
- Fix a faulty rule at its owner and check affected callers. Add abstractions, dependencies, and execution paths only to serve a concrete requirement.

## Architecture and runtime boundaries

- `owlspace-types` owns Serde DTOs, WebSocket frame schemas, and generated OpenAPI 3.1 contracts (`browser`, `machine`, and `internal` planes, with `webhook` added alongside its adapter). The client and CLI depend strictly on `owlspace-types` and stay decoupled from server internals.
- Contract generation follows one single-track pipeline: `make contracts` exports OpenAPI JSON to gitignored `target/openapi/*.json` and generates pure TypeScript types via `openapi-typescript` into `crates/owlspace-server/web/src/generated/browser-api.ts` and `deploy/cloudflare/worker/src/generated/internal-api.ts` (consumed through `openapi-fetch`). Register WebSocket frame schemas (`BrowserWsHint`, `GatewayPushRequest`) with `#[derive(utoipa::ToSchema)]` in `components.schemas` so one pass emits both HTTP paths and WS types. CI enforces zero drift with `make contracts-check`.
- Root `Cargo.toml` enforces `unsafe_code = "forbid"` and `clippy::all` + `clippy::pedantic` (`-D warnings` in CI), keeps `[profile.dev]` / `[profile.test]` compact (`debug = "line-tables-only"`, `incremental = false`) for parallel `.worktrees/`, and `deny.toml` enforces permissive third-party licenses across the BSD-3-Clause / AGPLv3 crate boundary plus RustSec advisory checks.
- `owlspace-server --mode gateway|core|all` selects adapters at startup. The Gateway handles socket admission handshakes, frame routing, and local keepalives. The Core owns policy and durable writes. `all` combines the adapters without changing their responsibilities. The [Remote MCP adapter](spec/09-http-ws-cli-and-mcp-contracts.md#server-side-remote-mcp) runs on Core and calls the same application services. See [component boundaries](spec/02-domain-and-crate-boundaries.md) and the [shared transport contract](spec/09-http-ws-cli-and-mcp-contracts.md).
- `--scheduler internal|external` selects the timer owner while sharing one PostgreSQL-backed `run_due_jobs()` and `run_maintenance()` (default 6h) contract. Notify the hot dispatch path after commit, and keep Cloudflare-specific routing, alarms, and the maintenance Cron trigger in deployment wiring.
- Audit every new loop, heartbeat, and check that could wake the Core or database. For background work, name the trigger, persisted deadline or intent, bounded batch size, and recovery after an interrupted attempt. Hosted work wakes on requests, scheduled deadlines, and low-frequency maintenance (default 6h); fixed high-frequency scans defeat that design. Keep the self-host cross-replica wait cap confined to internal scheduling. See [scheduling and hibernation](spec/10-pwa-ui-operations-and-tech-stack.md#demand-driven-scheduling-and-hibernation).

## PostgreSQL, SQLx, and transactions

- Install the baseline on empty PostgreSQL. Add forward-only migrations with the SQLx default `YYYYMMDDHHMMSS_<snake_case>.sql` format (14-digit UTC timestamp). Use a timestamp strictly above the highest merged version so [rolling verification](spec/08-storage-and-migrations.md) accepts the new suffix. Preserve applied migrations after the first supported persistent deployment. Run `make migrations-check` and test empty installation, upgrades, and rolling replacement.
- With managed PostgreSQL such as Neon, run Core over a transaction pooler and run SQLx migrations on a direct connection under a PostgreSQL advisory lock. Runtime correctness must not depend on session-level state, `LISTEN/NOTIFY`, or database business triggers.
- Scope operational joins and mutations by Workspace, and Organization mutations by Organization. Preserve the [lock order and commit fences](spec/08-storage-and-migrations.md#transaction-fences). Commit state, event, and outbox rows together; confirm authority and attempt generation before applying external results.
- Keep transactions short. Release connections and locks before awaiting external I/O, retry delays, or streams. For external work, claim and commit, perform the operation, then open a fresh fenced transaction to record the result. A WebSocket or streamed response must not retain an authentication connection.

## Space Files payload store

Core enables storage when `OWLSPACE_STORAGE_LOCAL_DIR` points to a persistent directory, or when `OWLSPACE_STORAGE_S3_ENDPOINT`, `OWLSPACE_STORAGE_S3_BUCKET`, `OWLSPACE_STORAGE_S3_ACCESS_KEY`, and `OWLSPACE_STORAGE_S3_SECRET_KEY` select a private, path-style bucket. `OWLSPACE_STORAGE_S3_REGION` defaults to `us-east-1`. Either credential can instead use its `_FILE` setting. The local directory is for a single Core instance and must support hard links.

The configured S3 endpoint also serves browser downloads. Use a hostname distinct from `OWLSPACE_PUBLIC_ORIGIN`. For an HTTPS app origin, deploy a non-loopback HTTPS storage endpoint. HTTP development and Compose deployments can use an HTTP storage endpoint on a separate host. Keep the storage origin free of app cookies and allow CORS reads from the app origin for ZIP archives.

The S3 adapter requires signed SHA-256 PUT, `CopyObject` that preserves the checksum, and the exact SHA-256 checksum on the subsequent `HeadObject`. The Docker integration test verifies `versity/versitygw:v1.9.0`. A backend that cannot return this proof cannot publish a version. Disable object versioning in the dedicated bucket or configure lifecycle expiration of noncurrent versions. Core deletes objects by key; it does not purge individual object versions. Configure a bucket lifecycle rule to expire `stage-` keys after one day or later, without touching final keys. Core normally deletes staging keys after the upload URL expires; the rule also catches a PUT that finishes after Core's delete. Backends must bound server-side copy completion to less than 24 hours: Core repeats uncertain candidate deletion after one day because a client timeout does not cancel copy processing at the backend.

## Security, privacy, and transport boundaries

- Treat human, Agent, and Machine credentials as separate authorities. Check Machine dispatch grants separately from principal data and action grants. Recheck current authority and scope at the owning operation; routing hints and artifact links grant no access.
- Require the specified Origin and CSRF checks at the browser boundary. Keep provider tokens and machine credentials out of browser code, Gateway attachments, logs, and event payloads. Keep internal endpoints off public ingress and authenticate internal calls.
- Bind delivery and revocation to the current connection epoch. Push only invalidation hints to browsers and reauthorize the subsequent HTTP fetch. Keep command execution and runtime tools on the enrolled Machine.
- Apply checked egress and bounded I/O to notification endpoints. Use the [permission model](spec/03-identity-permissions-and-privacy.md) and [Gateway/Core contract](spec/09-http-ws-cli-and-mcp-contracts.md) for transport and data boundaries.

## Embedded PWA and frontend standards

- Build the same-origin PWA with strict TypeScript and generated Browser API types. Keep the Core authoritative for authorization and workflow; show pending, failure, and conflict states where they affect user decisions.
- Use accessible controls, keyboard navigation, visible focus, and responsive layouts. Test the primary interactions in the UI and keep domain edge cases at their rule owners.
- Treat WebSocket frames as invalidation hints. Refetch on reconnect and focus, and clear account-scoped query state on logout or account change.
- Keep the Service Worker minimal for opt-in Web Push without fetch interception or offline shell caching, and keep authenticated responses, files, and credentials out of browser caches. Follow the [PWA asset and CSP contract](spec/10-pwa-ui-operations-and-tech-stack.md#embedded-installable-pwa).

## Testing strategy

Test at the cheapest layer that catches the regression. Use unit tests for pure rules and generated-contract checks for wire shapes. Use real PostgreSQL integration tests for migrations, isolation, lock ordering, concurrent claims and retries, and commit-time fences; mocks do not exercise these guarantees.

Run the shared Gateway/Core contract suite against the Rust Gateway and `wrangler dev` with the same controllable Core fixture. Exercise Core with PostgreSQL as well. Cover reconnect, stale epochs, pending-open and kick races, targeted invalidations, and local keepalives that generate no Core traffic. For scheduling, cover deadline insertion, concurrent earlier alarms, bounded due batches, a failed mutation response after commit, and recovery after Core replacement.

Exercise Remote MCP through both proxies with current and compatibility protocol revisions. Check OAuth discovery and audience binding, live-scope revocation, refresh reuse, current Agent authorization, `AutomationWrite` RBAC and audit logging, server-side Loop Guard checks, and static Skill manifests. For the CLI, follow the [cross-platform test matrix](spec/10-pwa-ui-operations-and-tech-stack.md#cli-release-and-cross-platform-ci).

Share expensive read-only inputs and give each test isolated mutable state. Wait for observable state or drive a controllable clock. Match unordered concurrent arrivals by business key; assert order only where the contract guarantees it. Use fixed sleeps only when elapsed time is the behavior under test.

Keep [CI dispatch](spec/10-pwa-ui-operations-and-tech-stack.md#repository-ci-dispatch) scoped to the union of known component inputs. Unknown paths and workspace-wide inputs select the full matrix. A draft PR gets light checks; readiness runs the selected component checks. Keep `owlspace-types` and reviewed portable CLI and Client sources independent of platform code and target-specific dependencies. Run `make test-scripts` to verify dispatch, gate outcomes, and the portability guard.

Repository CI runs native tests on Linux and Windows. While GitHub-hosted `macos-latest` is paused, run the macOS native suite on dedicated Apple Silicon hardware (`cargo test --locked --lib --bins --tests -p owlspace-types -p owlspace-client -p owlspace-cli`). The Release workflow retains its macOS builds and installer smoke tests.

Repository CI pins real S3 and interoperability tests to their fixture shards and distributes the remaining PostgreSQL tests in stable name order, filling the shard with the fewest tests first. When changing sharding or test runtime, compare the slowest shard and total runtime on the same runner with equivalent coverage and parallelism. Report missing infrastructure separately from passing tests.
