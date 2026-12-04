# 09. HTTP, WS, CLI, and MCP contracts

| Surface                | Route family                                             | Admission                                                                              |
| ---------------------- | -------------------------------------------------------- | -------------------------------------------------------------------------------------- |
| Browser PWA BFF        | `/api/browser/v1`, same-origin Browser WS at the Gateway | BFF session cookie; exact Origin on WS and mutations; CSRF proof on mutations          |
| Machine/Agent API      | `/api/machine/v1`, outbound Machine WS at the Gateway    | Route-specific Machine Credential, Agent Credential, PAT, or one-time enrollment token |
| OwlAuth webhook ingest | `/api/webhooks/owlauth/v1`                               | Raw-body signature, replay window, and configured Project/Application                  |

`owlspace-types` owns Serde DTOs, versioned WS envelopes, and separate `utoipa` OpenAPI contracts for Browser, Machine, webhook ingress, and internal Gateway/Core HTTP. Generate the PWA client only from the Browser contract. Browser requests never send machine bearers; the Machine API does not accept a browser cookie. Use explicit Workspace scope, optimistic `revision`, stable idempotency keys, and authority-bound opaque replay cursors. Return a conflict for stale revisions; an idempotent retry cannot reproduce a one-time secret.

## Shared Gateway/Core contract

The Gateway transparently proxies `/api/*` and PWA HTTP to the Core. Do not stream an upgraded client socket to the Core. Strip client-supplied internal routing headers, reject public `/internal/*`, and require a shared secret over private or TLS-authenticated transport for all internal calls. Only deployment configuration can supply the Gateway return route.

| Internal endpoint             | Direction                         | Semantics                                                                                                                                                                                                                                                                                                                                                                                                                               |
| ----------------------------- | --------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `POST /internal/v1/ws/auth`   | Gateway → Core                    | Validate requested Workspace, Machine bearer and daemon `generation`, or Browser session and Origin. Validate local scope and version or session; reserve the connection with `connection_epoch` and `gateway_url`. Return `{ kind, workspace_id, principal_id, machine_id?, epoch }` or `401/403`. Browser `principal_id` is the Member ID; Machine `principal_id` identifies its Machine transport subject and grants no data access. |
| `POST /internal/v1/ws/event`  | Gateway → Core                    | Confirm carrier registration with `ws_open`; forward non-ping Machine frames such as acknowledgements and presence/capability changes; report `ws_closed` for either kind. Validate the trusted Gateway and `(workspace_id, machine_id, epoch)` for Machines or `(workspace_id, principal_id, epoch)` for Browser lifecycle. Reject stale or revoked bindings.                                                                          |
| `POST /internal/v1/ws/push`   | Core → Gateway                    | Push a Machine wakeup to `(workspace_id, machine_id, epoch)` or send only `{ scope, seq }` to authorized Browser `member_ids` for the Workspace. Return `200 delivered` for a socket write, `410 not_connected` or `epoch_mismatch` for a missing or superseded carrier, and retryable `503` for a matching carrier still opening. Browser fanout is best effort; `200` means at least one matching write.                              |
| `POST /internal/v1/ws/kick`   | Core → Gateway                    | Idempotently close matching Machine or Browser sockets after revocation, disablement, logout, or epoch supersession. Scope the close to the affected epochs, including pending registrations, so delayed kicks do not close replacements.                                                                                                                                                                                               |
| `POST /internal/v1/jobs/tick` | Worker / `CoreSchedulerDO` → Core | Run [due jobs](08-storage-and-migrations.md#recovery-and-retention). Claim bounded batches with PostgreSQL `FOR UPDATE SKIP LOCKED` for due first attempts and retries for deliveries, notifications, and kicks, plus claim and lease expiry and cleanup. Return `{ next_wake_at: timestamp \| null }`, with timestamps in UTC RFC 3339. A failed tick leaves the schedule active and triggers bounded backoff.                         |

The Gateway installs the returned attachment in a pending state before sending `ws_open`, and holds application traffic until the Core revalidates the reservation and current authority and marks the carrier routable. While a matching epoch is pending, pushes either wait briefly for open confirmation or return retryable `503` instead of reporting the carrier absent, and kicks may close the pending socket immediately. If opening fails or authorization changed in the interim, the Gateway closes the socket; both sides drop stale frames at admission and before durable writes.

The Gateway answers Machine keepalives locally, accepts no business frames from browsers, and keeps credentials, Card data, and session secrets out of socket attachments. Browser `seq` values serve as view-invalidation hints that trigger reauthorized HTTP fetches. Agent mutations that can produce wakeups require both the Agent Credential and a server-issued execution context.

Every mutating Core route, including internal WS routes, returns `X-OwlSpace-Next-Wake-At` (UTC RFC 3339) when a committed mutation creates or advances a durable deadline or retry. Report the earliest affected deadline, including work due immediately. The Cloudflare Worker adapter consumes the hint on both internal and public calls and strips it from public responses. On `5xx` or timeout of a mutating Core call, arm a conservative fallback such as `now + 30s`: the mutation may have committed.

All scheduler paths use one atomic earlier-only arm operation: set the alarm if none is pending or if the requested time is earlier. There is no clear-alarm RPC. A tick returning `null` leaves any alarm armed concurrently in place. If the alarm handoff is lost after a commit, or a timed-out mutation commits after its fallback tick reads the schedule, durable work can wait for another trigger.

One shared contract suite runs against Rust `--mode gateway` and local `wrangler dev` with a controllable Core fixture. Cover auth, rejected scopes, edge keepalives without Core traffic, successful and stale-epoch pushes, reconnect, duplicate events, pending-open/revocation races, targeted Browser invalidations, and close/kick isolation. Core integration tests exercise the same contract with PostgreSQL.

## CLI and MCP

| Command                                               | Contract                                                                                     |
| ----------------------------------------------------- | -------------------------------------------------------------------------------------------- |
| `owlspace enroll`                                     | Exchange a one-time code and initialize a Machine profile                                    |
| `owlspace daemon`                                     | Run or manage the local service and inspect health                                           |
| `owlspace card`                                       | Inspect, assign, dispatch, claim, transition, and hand off authorized work                   |
| `owlspace fs ls\|pull\|push\|stat`                    | List, materialize, publish, and inspect Space Files                                          |
| `owlspace machine`                                    | Inspect fleets and scheduling instructions, and administer eligible Machines and credentials |
| `owlspace integrate install\|uninstall\|diff\|doctor` | Manage a local Agent adapter                                                                 |
| `owlspace mcp`                                        | Optional local `rmcp` stdio bridge                                                           |

CLI commands accept explicit profile and scope, expose machine-readable JSON, and return nonzero on failure. Human-proof operations go through the BFF; the CLI can direct the human there. MCP uses the same typed client and scoped credentials. It neither impersonates a browser nor grants Machine authority to Agents.

## Instructions and skills

Read authorized Workspace, Board, Column, Machine, and Agent `instructions` as Markdown. These describe behavior; server admission still uses roles, Groups, revisions, and fences. Integration bundles carry a versioned manifest, supported runtimes, owned target paths, and SHA-256 digests. Ship baseline bundles with the CLI; optional Workspace bundles are pinned versioned Space Files. Verify integrity and paths, preview the changes, and require the local owner's opt-in before activation. Local Working Memory is outside the bundle.

Next: [PWA, operations, and tech stack](10-pwa-ui-operations-and-tech-stack.md).
