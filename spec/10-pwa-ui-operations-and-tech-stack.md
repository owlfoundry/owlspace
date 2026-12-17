# 10. PWA, operations, and tech stack

## Embedded installable PWA

`crates/owlspace-server/web` builds the PWA with React 19, strict TypeScript, Tailwind CSS 4, Vite 8, TanStack Query 5, and Browser API bindings from `openapi-typescript` and `openapi-fetch`, following the shared [design system](../DESIGN.md). The decoupled [public website](../site/README.md) uses the shared UI language and its own [site design guidance](../site/DESIGN.md). Serve a Web App Manifest, icons, and a same-origin Service Worker for installation as an app. The browser UI remains available without installation.

| Surface        | Responsibility                                                                                                                        |
| -------------- | ------------------------------------------------------------------------------------------------------------------------------------- |
| Inbox          | Personal notices grouped by anchor, category tabs, and Done                                                                           |
| Boards         | Custom Columns, dependencies, assignees and execution Agent, editable comments, handoffs, Blocking Gates, Card following, and history |
| Channels       | Public and private discussions, unread and mention indicators, Agent attention, and linked Cards                                      |
| Agent DMs      | Canonical conversations between a human and an Agent                                                                                  |
| Files          | Authorized permanent Space Files and temporary Chat Files                                                                             |
| Automation     | Schedules and event triggers, ordered target Agents, run outcomes, and change history                                                 |
| Fleet & Agents | Machine enrollment, Workspace bindings, Groups, scheduling instructions, runtimes, and presence                                       |

Discover deployment tenancy mode (`single_organization` vs `multi_organization`) and optional extension capabilities through the Browser API (`CapabilitiesProvider`). Open-source self-host runs in `single_organization` mode with no Organization switcher, no Organization creation UI, and no dead or locked extension controls; multi-tenant wrappers advertise `multi_organization` and render only the extension surfaces authorized for the current caller. An account created on first login starts with a standard team Organization and its default Workspace; the owner can invite viewers and additional members under the normal rules.

Account credential settings list [MCP OAuth grants](03-identity-permissions-and-privacy.md#mcp-oauth-delegation), [Scoped PATs and 10-minute setup codes](03-identity-permissions-and-privacy.md#scoped-pats-and-exchange-codes) together. The human can create a fixed `mcp_only` MCP API key, a general `all` PAT, or a one-time code. Show the OAuth client or credential label, surface, Organization, Workspaces, scopes, and expiry where applicable. Show the same non-secret setup ID when issuing a code and on the PAT created by its redemption. The human can revoke each OAuth grant or PAT and cancel any unredeemed code.

The Browser WS connects to the Thin WS Gateway and carries only invalidation ticks. Refetch authorized data after reconnect and on focus; notifications and changes are durable in the Core even when no Browser socket is open.

Build Vite with relative asset paths (`base: './'`) so one prebuilt `web/dist` artifact is relocatable at runtime under a configurable `--pwa-base-path` (default `/`): when `base_path != "/"`, redirect bare `{base_path}` to `{base_path}/`, render the embedded SPA `index.html` response with `<base href="{base_path}/">` so nested SPA deep links (such as `/app/org/board`) resolve relative `./assets/...` paths cleanly against `{base_path}/`, and pass the same normalized `{base_path}/` to the client router, dynamic `manifest.webmanifest` (`id`, `start_url`, `scope`, icons — pinning `id` and `start_url` to `{base_path}/` so installing from any nested board URL always installs one unified OwlSpace app rather than per-board shortcuts), `sw.js`, and default post-auth BFF redirects. Clear in-memory query state on account change and logout. Embed `web/dist` with `rust-embed` 8, validate an exact SHA-256 manifest in `build.rs` and at startup, and fail on mismatch. Allow downstream Cargo consumers to supply prebuilt `web/dist` and manifest files via a build-time override (`OWLSPACE_PWA_DIST_DIR`) so Cargo git dependencies build without running Node.js inside read-only dependency checkouts. Fingerprinted assets are immutable; HTML, manifest, and worker entry revalidate or use `no-store`. Enforce same-origin `base-uri 'self'`, script, style, and worker CSP, and `connect-src 'self'` extended only with the configured object-store upload/download origin when direct presigned R2/S3 storage is enabled (with bucket CORS allowing `PUT` and `x-amz-checksum-sha256` from the app origin); deny inline script/style, framing, and object embeds. Bundle public assets locally.

### Sign-in and protected actions

When OwlAuth is enabled, use its [public sign-in configuration](09-http-ws-cli-and-mcp-contracts.md#browser-session-and-administration) to present provider buttons, and pass the selected provider key and current UI locale when starting hosted sign-in. Keep the general OwlAuth sign-in action available if provider discovery fails. Render local password sign-in when the deployment advertises it.

Submit protected Browser actions with the session-bound CSRF proof. Require the current password only on the local password-change form.

### Inbox and reminders

Show the four [Inbox categories](05-event-bus-wakeup-and-loop-guard.md#native-inbox) and a Done view. Expand each anchor group to its individual notices. Opening a notice marks that seen notice read; group or bulk actions apply only to the notices seen. Present Follow and Unfollow on readable Cards. Reuse normal authorized resource views for navigation from Inbox.

Show [Web Push controls](05-event-bus-wakeup-and-loop-guard.md#web-push-reminders) only when the Browser API advertises a VAPID public key and the client supports subscription. Keep the same-origin `sw.js` scoped to `{base_path}/` and dedicated to reminders: no `fetch` interception, offline shell caching, or caching authenticated responses, credentials, or file bytes. On `notificationclick`, focus an existing same-origin OwlSpace client within that scope or open one, and navigate to the generic Inbox at `{base_path}/inbox`.

When a focused client for the subscribed account can refetch the Inbox, suppress redundant OS alerts where the browser permits it. For [user-visible push](https://developer.apple.com/documentation/usernotifications/sending-web-push-notifications-in-web-apps-and-browsers), display the reminder with its replacement `tag`. The app uses `navigator.setAppBadge` and `clearAppBadge` where supported, updating from the authenticated Inbox unread count and clearing on logout or account switch. The Service Worker does not derive badge counts from a push payload.

### Channels, DMs, and Files

Show public and authorized private Channels and the signed-in account's Agent and Human DMs. Open Human DMs from the Workspace member roster. Show `appear_offline` in the signed-in account's preferences. Render unread state and an `@` badge from [server-owned cursors and mentions](02-domain-and-crate-boundaries.md#channels-and-direct-messages). Subscribe to scoped Browser invalidations and refetch through the Browser API. Clear the affected view on access loss. Show unavailable DMs as read-only while the account retains history access. `New context` adds a divider to the same timeline and leaves earlier messages visible.

Render Channel and Agent DM activity from the [detail projection](09-http-ws-cli-and-mcp-contracts.md#channel-agent-activity) and refresh it on scoped invalidation. Show `thinking` for live work and only the safe failure reason supplied by Core for a failure. Offer Retry to eligible human writers when the projection is retryable. Keep the same request key when resending an uncertain submission and use the refreshed snapshot to show the resulting activity.

Render resolved `#number` and canonical Card URL references as inline chips. Display explicit and created-from-message links in a compact Card strip, using the [authorized summaries](09-http-ws-cli-and-mcp-contracts.md#channels-messages-and-card-links). Refresh summaries on relevant Board or Workspace invalidation and discussion refetch. Show `#number` on Cards and expose Linked Discussions only for readable sources. The Card picker and create-from-message action use structured references.

Workspace settings show public and private creation policies to Workspace administrators. Channel settings expose membership, `posting_policy`, project and context reset controls to authorized managers. Show inherited and effective [Loop Guard values](09-http-ws-cli-and-mcp-contracts.md#loop-guard-settings) at each supported scope.

The Files surface separates versioned **Space Files** from temporary **Chat Files**. Filter Chat File listings by the caller's current discussion access. Offer download, promote to Space Files, and manual delete where authorized; show metadata without a download for expired or evicted attachments. Promotion identifies the destination Workspace and its file visibility before confirmation, especially when copying a private Channel or DM attachment into broader visibility. For [safe inline preview](06-space-files-and-cli-access.md#chat-files), add only the configured isolated download origin to CSP `img-src` and `media-src`.

### Local projects and fleet setup

Show authorized Machine directories by project name and local path. Offer a project picker for Workspaces, Boards, Cards, authorized public and private Channels, and Agent DMs, select the unique name match automatically, and allow explicit per-Machine mapping when needed. When no available project matches, show that the run uses its greenfield directory. Use the [local project rules](cli/project-workspaces.md#select-or-generate-a-project). Manual directory registration stays in the CLI.

Show a copyable one-line enrollment command for a Local Machine and a one-line connection command for a registered Local Agent. Commands contain only short-lived one-time codes, and the PWA does not persist them in browser storage. An existing Local Agent without an active credential can receive a replacement code. Explain that local harnesses run as the OS user. Use the ownership flag to distinguish a caller’s Machines from other visible Machines. The fleet view allows authorized operators to revoke Machine or Agent credentials.

### Cloud managed Agents

In Fleet & Agents, distinguish Local and Cloud Machines. Let authorized administrators choose a shared or selected Workspace scope and manage a [provider connection](09-http-ws-cli-and-mcp-contracts.md#cloud-managed-agent-apis), attach its Machine to Workspaces, and grant dispatch through existing Groups. Show provider, connection and verification status, and webhook setup. A carrierless connection has no Machine enrollment or WS presence indicator; show provider availability separately.

Offer **Refresh** and a read-only catalog with selectors for the [provider's typed binding](07-daemon-and-agent-integrations.md#provider-bindings). Show only supported resource types and lightweight invocation overrides. Direct Agent, prompt, skill, model, environment, connection, and vault edits to the provider. Show the Agent Credential once on issuance for provider-side Remote MCP setup, and keep the binding unavailable for dispatch until verified. Explain that unattended tool approval defaults on and show `approval_required` or `intervention_required` from the current settled turn when it needs a human action.

### Card organization and Saved Views

Show priority, Milestone, Labels, and sub-card progress on Cards. Let authorized writers set a parent across Boards, attach active Milestones and Labels, and remove archived attachments. Preserve access to filtered children when their parent is outside the current presentation. Refetch parent projections using the [Card organization replay](05-event-bus-wakeup-and-loop-guard.md#card-organization-replay) even if the parent's revision is unchanged.

Apply the [effective Saved View](04-kanban-state-machine-and-handoffs.md#saved-views) at each Board or Workspace anchor. Make the personal and shared scopes explicit in the selector and default controls. Show the Workspace terminal auto-archive interval and each Board's inherited or effective override to Workspace readers. Offer policy editing to callers with `ManagePolicy`. Review long-idle `backlog` through a view; it is not eligible for terminal auto-archive.

### Board Agent and Card execution indicators

Show the Card workflow Column independently from its [Agent task execution status](09-http-ws-cli-and-mcp-contracts.md#board-agent-and-card-execution-status). Display simple Agent presence (`online`, `busy`, `offline`, `unknown`) and the latest task state when available, including an unknown observation if execution can no longer be established. A stalled or disconnected Agent does not disable otherwise authorized Card movements. A normal move out of `active` fences the claim and does not certify that the old process stopped.

Use the authorized Board and Card API reads for these indicators. Refetch on scoped invalidations, reconnect, and focus. Do not derive execution state from WebSocket connectivity alone or poll Core just to refresh an advisory badge. Viewers see only authorized status and do not get execution controls.

### Outbound integrations

In Organization settings, authorized admins manage the list of default webhooks. Workspace admins manage inheritance and additional Workspace webhooks. For each webhook show its explicit subscribed event types and recent delivery results; signing secrets are write-only after provisioning. See [outbound webhook delivery](05-event-bus-wakeup-and-loop-guard.md#outbound-webhooks).

### Connectors

Settings → Runtime → Connectors provides one page with Personal, Workspace, and Organization scope tabs. Members can inspect visible Connectors and their cached tools. Management follows the scope permissions in the [HTTP Connector API](09-http-ws-cli-and-mcp-contracts.md#http-connector-api). Organization admins manage the Composio key in Organization scope. Credential fields are write-only.

A Connector OAuth callback returns to Account, where a status notice links back to Connectors.

### Canonical paths

OwlSpace Cloud uses one origin for the static public site, app, APIs, and private consoles. Self-host serves the embedded app at the origin root and does not embed the public site. The app entry anchors the manifest ID, start URL, and Service Worker scope in each deployment.

| Surface                   | Cloud (`owlspace.app`)                                                                             | Self-host (`space.example.com`)                                                     |
| ------------------------- | -------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------- |
| Public landing            | `/` and [localized landing paths](../site/README.md#locales-and-seo)                               | Not served                                                                          |
| App entry and PWA scope   | `/app/`                                                                                            | `/`                                                                                 |
| Inbox                     | `/app/inbox`                                                                                       | `/inbox`                                                                            |
| Workspace Board           | `/app/{org}/{ws}/boards/{board}`                                                                   | `/{ws}/boards/{board}` in the fixed Organization                                    |
| Workspace Card            | `/app/{org}/{ws}/cards/{card_id}` or `/app/{org}/{ws}/cards/by-number/{card_number}`               | `/{ws}/cards/{card_id}` or `/{ws}/cards/by-number/{card_number}`                    |
| Bootstrap and onboarding  | `/app/invite/{token}`                                                                              | `/setup`, `/invite/{token}`, `/reset-password/{token}`                              |
| Private consoles          | `/billing/orgs/{id}`, `/admin/*`                                                                   | Not served                                                                          |
| APIs and OwlAuth webhooks | `/api/browser/*`, `/api/machine/*`, `/api/webhooks/owlauth`; Cloud extensions under `/api/cloud/*` | `/api/browser/*`, `/api/machine/*`, `/api/webhooks/owlauth` when OwlAuth is enabled |
| Cloud analytics ingress   | `/ingest/*` (owned by Cloud)                                                                       | Not served                                                                          |

[Remote MCP and OAuth discovery](09-http-ws-cli-and-mcp-contracts.md#server-side-remote-mcp) are served at origin-root API and well-known paths in both deployments. The authorization server at `{base_path}/oauth/authorize` hands valid requests to the app's `{base_path}/oauth/consent` page. The Cloud Service Worker is scoped to `/app/` and handles opt-in Web Push only without intercepting HTTP navigation. The public root remains accessible after sign-in.

## Hosted and self-hosted operations

- **Cloudflare Gateway:** `WorkspaceHubDO` is a TypeScript transport adapter under `deploy/cloudflare/worker/`. Export composable Worker handler factories alongside `WorkspaceHubDO`, `CoreAppContainerDO`, and `CoreSchedulerDO` so downstream Worker wrappers can handle edge static assets or route guards before delegating application and extension paths to the core proxy (preserving `X-OwlSpace-Next-Wake-At` consumption and stripping across all proxied routes). Route with `idFromName(workspace_id)`. Use `ctx.acceptWebSocket(ws, tags)` with `machine:{machine_id}` and `browser:{member_id}` and `ws.serializeAttachment(metadata)` with a less-than-2-KiB per-socket budget. Re-serialize when admission changes from pending to open; after hibernation, recover routing state with `ctx.getWebSockets()` and `ws.deserializeAttachment()`. Install `ctx.setWebSocketAutoResponse(new WebSocketRequestResponsePair("ping", "pong"))`. The hub uses no Durable Object SQLite or KV and has no database connection. Idle eligible hubs hibernate; static ping/pong does not wake the hub or Core. Each hub has a 32,768-connection platform ceiling, which bounds socket count separately from throughput capacity.
- **Cloudflare Core:** Route HTTP across a stateless `CoreAppContainerDO` pool. `idFromName(workspace_id)` is for the hub only; Core replicas are shared across Workspaces. Each replica runs `owlspace-server --mode core` and accepts no long-lived client sockets. Keep the hub binding stable through Core-only releases. Warm and verify replacement capacity, shift HTTP routing, and drain in-flight requests. Idle Core replicas can scale to zero independently of open Browser and Machine sockets. Use managed PostgreSQL and R2; the container disk is disposable.
- **Self-host:** Run the same Rust binary and image in two containers with `--mode gateway` and `--mode core`, plus PostgreSQL and S3/MinIO. The Rust Gateway uses an in-memory socket map and local ping/pong. No Node.js or `workerd` runs in these images. `--mode all` combines adapters for development or simple installs. A production Core rollout keeps the Gateway online while replacement capacity becomes ready. Gateway releases or failures trigger client reconnect and replay, whereas Core-only rollouts keep client sockets attached.

Each Core replica defaults to five PostgreSQL connections. Configure `OWLSPACE_DB_MAX_CONNECTIONS` (or `--db-max-connections` / `db_max_connections`) from 1 to 32. Size the per-replica limit against the pooler and deployment-wide connection budget. Structured events report pool acquisition time, scheduler wake lag, oldest expired maintenance work, pruned rows, and busy skips.

Both deployments proxy [Remote MCP](09-http-ws-cli-and-mcp-contracts.md#transport) to the Core pool without replica affinity; bounded request streams end with their request and do not hold idle Core capacity.

Set `OWLSPACE_CONNECTOR_ALLOW_PRIVATE_HTTP=false` to require HTTPS DNS endpoints under the [outbound URL policy](09-http-ws-cli-and-mcp-contracts.md#outbound-url-policy). The default `true` also permits HTTP endpoints and private or local hosts for self-hosted or LAN MCP servers. Both modes reject embedded credentials, fragments, malformed URLs, and port zero. MCP and OAuth credential requests disable redirects. OAuth discovery permits bounded same-origin redirects under the same URL policy. Hosts running shared or hosted Core instances enforce private and metadata network restrictions at the egress layer. Configure the same `OWLSPACE_WEBHOOK_ENCRYPTION_KEY` across replicas before provisioning authenticated Connectors; `none` requires no key.

[Composio Connectors](09-http-ws-cli-and-mcp-contracts.md#composio-cloud-connectors) use fixed provider endpoints independent of the private HTTP setting. Before enabling them, configure the shared encryption key and keep the Composio project-level callback verifier disabled.

The production target is zero-downtime Core-only rollouts without dropping Gateway sockets, in both topologies. Use compatible database and internal contract changes across rolling deployments; apply compatible expand migrations first and retire the prior Core before contract migrations. Readiness covers schema, required serving dependencies, and any registered `ReadinessCheck` extension hooks. Validate Core replacement under live sockets, failed pushes, worker recovery after scale-to-zero, and the shared contract against both gateways. Track event lag, delivery age, dead letters, Guard trips, socket failures, and notification outcomes without logging secrets or payloads.

## Demand-driven scheduling and hibernation

Wake the Core for requests, committed work deadlines, and low-frequency maintenance (default every 6 hours). This design supports idle scale-to-zero without high-frequency polling; deployments choose capacity and inactivity tuning.

- **Hot path:** After commit, Core can send immediate best-effort WebSocket invalidations through the Gateway (`WorkspaceHubDO` on hosted). Internal scheduling also signals the in-process `DrainWorker`; external scheduling drains durable work through explicit scheduler calls. Durable intent and attempt records in PostgreSQL survive Core process loss.
- **Cold path:** `owlspace-server` wires the same PostgreSQL-backed [`run_due_jobs()` and `run_maintenance()`](08-storage-and-migrations.md#recovery-and-retention) contracts at process startup. The scheduler mode selects timer ownership while keeping business logic identical and free of Cloudflare environment branches.

Webhook, Web Push, and managed Agent intents share the due-job drain, whether a Core timer or an external scheduler owns the next wake. Provider polling and heartbeat renewals arm deadlines only while an intent needs reconciliation; a verified provider webhook can advance the same deadline. A committing producer carries the earliest due deadline in `X-OwlSpace-Next-Wake-At`; a sweep returns the earliest retry deadline or outstanding lease. Core startup and readiness require the persistent webhook encryption key when registrations exist. Configure the same key across all replicas before enabling webhook provisioning.

| Scheduler mode                             | Timer owner                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             |
| ------------------------------------------ | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `--scheduler internal` (self-host default) | A Tokio loop checks due work at startup, sleeps until `next_wake_at` (or waits for local `Notify` when none exists), and wakes early on `Notify` after commits that create or advance a deadline. `--scheduler-max-wait` caps that wait at 60 seconds by default to discover cross-replica writes; set it to `off` to disable the cap. A separate maintenance loop runs `run_maintenance()` on `--maintenance-interval` (default `6h`; set to disable when driven externally via [`POST /internal/jobs/maintenance`](09-http-ws-cli-and-mcp-contracts.md#shared-gatewaycore-contract)). |
| `--scheduler external` (Cloudflare hosted) | Core starts neither timer loops nor a `DrainWorker`. `CoreSchedulerDO.alarm()` calls [`POST /internal/jobs/tick`](09-http-ws-cli-and-mcp-contracts.md#shared-gatewaycore-contract) through the Core pool and submits the returned deadline (or bounded backoff on failure) through the earlier-only arm operation. A Cloudflare Cron Trigger (default `0 */6 * * *`) calls [`POST /internal/jobs/maintenance`](09-http-ws-cli-and-mcp-contracts.md#shared-gatewaycore-contract) and arms `CoreSchedulerDO` earlier-only if `next_wake_at` is returned.                                  |

A maintenance call starts or resumes one bounded PostgreSQL slice. The returned deadline lets the ordinary tick continue draining the fixed-cutoff pass without waiting for the next six-hour trigger. The hosted alarm uses the same earlier-only deadline path for maintenance and due work. On a failed response, use the earlier of the `X-OwlSpace-Next-Wake-At` deadline and the 30-second retry fallback so committed work remains timely.

Maintenance reports expiration lag from the applicable expiration threshold. File accounting counts Workspaces reconciled, separately from expired rows pruned and Cards archived.

Core defaults to 128 MiB per Chat File and 32 attachments per message or comment. Object copy allows up to 180 seconds; Remote MCP request upload allows up to 30 seconds.

## Implementation selections

| Concern                               | Selection                                                           |
| ------------------------------------- | ------------------------------------------------------------------- |
| Core, Rust Gateway, HTTP, and tracing | Rust, Tokio, Axum, Tower, `tower-http`, `tracing`                   |
| PostgreSQL and reviewed interfaces    | PostgreSQL 17, SQLx; Serde and `utoipa` in `owlspace-types`         |
| Clients and delivery transport        | `reqwest` over TLS, typed Tokio WebSockets, checked outbound egress |
| Payloads                              | S3-compatible Rust adapter and persistent filesystem adapter        |
| CLI and daemon                        | `clap`, platform service and credential adapters                    |
| CLI updater                           | `reqwest` over `rustls`, `sha2`                                     |
| Server-side Remote MCP                | `rmcp` 3.x on Core's Streamable HTTP adapter                        |

## CLI release and cross-platform CI

The CLI release pipeline targets six standalone binaries where GitHub-hosted runners can build and validate them:

| Platform            | Targets                                                   |
| ------------------- | --------------------------------------------------------- |
| Linux (static musl) | `x86_64-unknown-linux-musl`, `aarch64-unknown-linux-musl` |
| macOS               | `aarch64-apple-darwin`, `x86_64-apple-darwin`             |
| Windows             | `x86_64-pc-windows-msvc`, `aarch64-pc-windows-msvc`       |

Publish the standalone installers, `release-manifest.json`, `SHA256SUMS`, and GitHub Artifact Attestations for SLSA build provenance alongside the binaries. `release-manifest.json` binds each release `version` to its `targets[]` archive filenames and SHA-256 digests and may include upgrade gates: `breaking` (boolean, defaults to `false`) and `min_auto_upgrade_from` (minimum installed version for automatic upgrade). [Standalone installation and upgrades](cli/installation-and-upgrades.md) verify the SHA-256 digest before activation. `cargo binstall owlspace-cli` uses the tagged CLI archives and their `owlspace-<version>-<target>/owlspace[.exe]` layout.

GitHub Releases is the release authority; publish OSS independently of Cloud and its CDN. GitHub serves latest metadata under `latest/download/` and immutable tagged files under `download/v<version>/`. The official CDN and custom mirrors serve latest metadata at `latest/{release-manifest.json,SHA256SUMS}` and byte-identical release metadata and archives at `v<version>/`. Sync the official CDN manually after OSS publication, uploading the immutable version directory before updating latest metadata.

A manual Release workflow run accepts a version and requires `dry_run=true`. It validates the development sentinels and migration baseline, generates release notes offline, runs the six native installer smokes and both Linux server builds with four OpenAPI exports, verifies the final checksums, and smoke-tests a local amd64 image against PostgreSQL 17. The assembled files are available for one day as the `release-assets` Actions artifact. Real publication and attestations run only on release-branch or tag pushes.

Repository CI selects component checks from the changes in pull requests and pushes to `main`. When selected, the full Rust workflow runs the Linux PostgreSQL 17 suite. Packaging follows the inputs to the published crates and embedded PWA build. Native macOS and Windows CLI tests follow `owlspace-types`, `owlspace-client`, `owlspace-cli`, the workspace manifests, Rust toolchain and Cargo configuration, and the Rust workflow.

Changes to CI routing and `main` pushes without a usable comparison base run the full applicable matrix. The weekly schedule and manual Repository CI runs also run the full matrix. Within Repository CI, image smoke checks are specific to pull requests; the separate Release workflow runs its own full target matrix and release image smoke.

Native CLI tests cover traversal, symlinks and Windows reparse points, user-only Unix domain socket versus named pipe IPC, SHA-256 verified binary swap and forward-compatible local state migration, per-user service definition generation, and zero-residue Skill install, sync, and uninstall.

## Extension seams

`owlspace-server` builds as a Rust library with a thin binary entry point so downstream distributions depend on it as a crate without forking application logic. Commercial plans, payment workflows, and operator consoles live outside this repository.

- **`OrganizationCreated`:** Initializes wrapper policy for each newly created Organization on the same transaction, including first-login team creation. Core calls it before admitting the initial seat and default Workspace.

- **`QuotaPolicy`:** Supplies effective Organization authority and storage limits, Workspace automation limits, retention policy, and optional `manage_url`. A policy evaluates admission on the provided transaction. The Browser session context uses a separate, read-only suspension projection on its session snapshot; the default projection is `false`. Core locks accounts and the Organization before checking fleet admission and locks Workspaces afterward. Active Machine credentials count once per Organization across all bindings; an Agent registration counts in its Workspace until removal or Workspace deletion. Deployments may supply their own quota exemptions through the same policy. The default counts managed and local fleet resources alike. `check_write_access` denies new writes for a suspended Organization while reads, downloads, exports, and deletions retain their ordinary authorization. Core applies the [Loop Guard](05-event-bus-wakeup-and-loop-guard.md#loop-guard).

- **`UsageSink`:** A best-effort callback installed with `ServerBuilder::with_usage_sink`. Core records net storage ledger deltas, authorized download bytes, committed delivery attempts, committed schedule and trigger firing decisions, active resource changes, and quota rejections. Chat-to-Space promotion reports both the reservation and its conversion to used Space bytes. Deployments can count externally tracked bytes against the Organization's total storage limit while retaining the full limit in quota errors. Publication follows transaction commit or, for a rejection, successful rollback. A wrapper publishes the effects returned by library operations after it settles its transaction. Sink errors and deadlines are isolated from business outcomes. The open-source default installs no sink, adds no telemetry dependencies, and starts no metering tasks.

- **`ExtensionRoutes`:** `ServerBuilder::with_extension_routes` passes `ExtensionContext` (`auth`, optional `files`, `jobs`, and `wake`) to mount a deployment's routes before the embedded PWA fallback. Space Files exposes authorized path and version metadata; trusted callers can use the payload store's bounded reads and immutable copies after obtaining an authorized object key. Authenticated routes use Core's verified session, exact Origin/CSRF, live OwlAuth admission, and `Authorizer::organization` on the request transaction. Wrappers may separately mount raw-body ingress routes for externally signed webhooks. A committing route may emit `X-OwlSpace-Next-Wake-At` for deferred work and configure its own response CSP.

- **`CapabilitiesProvider`:** Supplies neutral extension API descriptors (`api_capabilities`: `{ id, base_path }`, empty in the open-source binary), caller-scoped UI surface descriptors (`surface_id`, `scope`, `slot`, `label`, `href`), and optional dismissible deployment `notices` (`notice_id`, `severity`, `message`, optional `href`, `dismissible`, dismissed locally per `notice_id`) to Browser (`GET /api/browser/capabilities`) and Machine (`GET /api/machine/capabilities`) capability discovery so the embedded PWA and CLI expose only capabilities advertised and authorized by the target deployment.

- **`McpExtensionProvider`:** Registers deployment-specific tools and compiled static [SEP-2640 Skills](09-http-ws-cli-and-mcp-contracts.md#sep-2640-skills) on the Core's Remote MCP endpoint. Core rejects colliding registrations at startup. The same static tool schema drives discovery and HTTP routing-header validation. Discovery rechecks Workspace read authority; invocation authorizes the registered Workspace action in the operation transaction. The wrapper receives the validated Workspace and principal identities and the transaction connection. Commit durable changes and release database locks before external I/O by returning an `AfterCommit` phase. Any later writes use their own transaction and recheck their authority and attempt fences. Register the earliest affected deadline in the transaction or report it after a later commit. Core propagates committed deadlines on both successful and failed tool results.

- **`AgentMcp`:** A built Core exposes the current tool directory, direct tool calls, and read-only Instructions, Memory, and Skills queries. The caller presents an active Core Agent Credential; Core shares Remote MCP schemas, authorization, and byte budgets. The caller keeps its execution within its own run lease and contributes the returned wake deadline to the enclosing job or response when using an external scheduler. Authorized discussion reads expose bounded Channel and comment pages and separate revision-aware detail reads.

- **`ManagedAgentExecutor`:** Core resolves each managed delivery to exactly one registered executor using durable Machine ownership in PostgreSQL. The built-in [BYO connector](07-daemon-and-agent-integrations.md#byo-cloud-managed-agent-services) and downstream wrappers own disjoint Machines. A carrierless Machine with a missing or unavailable driver fails closed; a local or explicitly Gateway-backed Machine keeps its Gateway route. `check_availability(ctx, machine_id, agent_id) -> Available | Unavailable(reason)` supplies firing-time availability for schedules and event triggers, outside Workspace locks, and can inform direct attention admission. The Core commits one selected target at firing; execution failures do not select another. The seam exposes typed Core operations for claim, lease renewal, completion, authorized reads, and scoped writes. `AuthService` exposes library-only managed Machine registration, attachment, and disablement, plus managed Agent registration and disablement. These helpers require a verified human caller and share fleet credentials, authority fences, quota policy, audit, and carrier kicks. The wrapper owns the transaction and releases credentials and publishes effects after commit. Core owns authorization, audit attribution, the Loop Guard, receipt deduplication, and claim and run fences.

- **`DueJobHook`, `MaintenanceHook`, and `ReadinessCheck`:** `DueJobHook` lets a wrapper register time-sensitive bounded outbox/retry jobs inside `run_due_jobs()` and contribute their earliest `Option<next_wake_at>` to the shared scheduler deadline (so scale-to-zero deployments wake accurately for extension retries). `MaintenanceHook` registers bounded, low-frequency tasks in the durable maintenance pass. A hook that creates due work causes an ordinary tick to observe the new deadlines. `ReadinessCheck` extends Core readiness checks to verify wrapper schema versions and dependencies.

Return to the [specification index](README.md).
