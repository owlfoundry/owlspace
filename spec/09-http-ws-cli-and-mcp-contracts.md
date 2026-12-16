# 09. HTTP, WS, CLI, and MCP contracts

| Surface                | Route family                                                          | Admission                                                                                                                           |
| ---------------------- | --------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------- |
| Browser PWA BFF        | `/api/browser`, same-origin Browser WS at the Gateway                 | Exact Origin on WS and all mutations; BFF session cookie and session-bound CSRF on authenticated writes                             |
| Machine/Agent API      | `/api/machine`, outbound Machine WS at the Gateway                    | Route-specific Machine Credential, Agent Credential, Scoped PAT (`all`), or route-specific one-time enrollment or PAT exchange code |
| Server-side Remote MCP | `POST /api/mcp`                                                       | [OAuth access token, Scoped PAT, or Agent Credential](#bearer-admission)                                                            |
| MCP OAuth facade       | `/.well-known/oauth-*`, `/api/oauth/*`, `{base_path}/oauth/authorize` | [OAuth metadata and client endpoints; BFF session for consent](#oauth-21-for-remote-mcp)                                            |
| Cloud Agent webhooks   | `POST /api/cloud-agents/webhooks/{machine_id}`                        | Per-connection Standard Webhooks signature and replay checks                                                                        |
| OwlAuth webhook ingest | `/api/webhooks/owlauth` (when OwlAuth enabled)                        | Raw-body signature, replay window, and configured Project/Application                                                               |

`owlspace-types` owns Serde DTOs, versioned WS envelopes, and separate `utoipa` OpenAPI contracts for Browser, Machine, webhook ingress, and internal Gateway/Core HTTP. Generate the PWA client only from the Browser contract. Browser requests never send machine bearers; the Machine API does not accept a browser cookie. Use explicit Organization or Workspace scope, optimistic `revision`, stable idempotency keys, and authority-bound opaque replay cursors. Return a conflict for stale revisions; an idempotent retry cannot reproduce a one-time secret.

Read-only `/usage` reports storage `used`, `reserved`, `limit`, and `max_file_size_bytes` at the requested scope, plus the Organization's Chat Files capacity and effective retention. Workspace usage reports its active Machine bindings, Agents, and active schedules and triggers with Workspace automation limits and retention. Organization usage reports active seats, Workspaces, deduplicated Machines, and Agents with their Organization limits, plus aggregate schedule and trigger counts. Both report Organization replay and audit retention policy and optional `manage_url`.

A quota rejection returns HTTP `409` or equivalent MCP error data: `quota_exceeded` with `scope`, `metric`, `limit`, optional `current` when the count is visible, and optional `manage_url`. A suspended Organization denies new writes with `403 organization_suspended`. Read, download, export, and deletion remain available under their ordinary authorization.

The Browser API, Machine API, and Remote MCP expose authorized Card moves, including opening and resolving [Blocking Gates](04-kanban-state-machine-and-handoffs.md#notifications-and-blocking-gates) under `CardWrite` and the current Card `revision`. The Browser API, Machine API, and Remote MCP expose authorized Card comments and [schedule and event-trigger management](05-event-bus-wakeup-and-loop-guard.md#schedules-and-event-triggers). The Browser and Machine APIs also expose Card assignments and activity logs. Personal Inbox and notification settings use the BFF, alongside account management, tenant administration, and credential issuance.

## Browser session and administration

`GET /api/browser/auth/session` returns identity, CSRF proof, password-change state, and `SessionContext` scope discovery. One read-only snapshot covers current Organization memberships, suspension, and readable Workspaces, including archived Workspaces. Effective Workspace roles account for `default_access` and Organization administration even without an explicit Workspace Member. The server identifies the default Workspace from the Organization's default ID. A session requiring a password change receives an empty Organization list until the change completes. Login returns only the session account ID, CSRF proof, and password-change state. `PATCH /api/browser/me` updates the signed-in account's display name.

`GET /api/browser/setup` returns `204` when local first-run setup is available and `404` otherwise. `POST` on the same path creates the initial owner (`201`), requires exact Origin, and is rate-limited. `{base_path}/setup` is the app page.

The following paths are relative to `/api/browser`. `O` denotes `/organizations/{org}` and `W` denotes `O/workspaces/{workspace}`. Authorization follows the [Organization and Workspace rules](03-identity-permissions-and-privacy.md#organization-administration-and-invites). Reads require a valid session except the public invite preview; authenticated mutations also require exact Origin and CSRF proof.

| Method            | Path                                       | Operation                                                                                                                                   |
| ----------------- | ------------------------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------- |
| `POST`            | `/organizations`                           | Create a team Organization and its default Workspace (multi-Organization only).                                                             |
| `PATCH`           | `O`                                        | Rename an Organization.                                                                                                                     |
| `GET`             | `O/members`                                | List active Organization memberships.                                                                                                       |
| `PUT`, `DELETE`   | `O/members/{account}`                      | Set or remove a role; require the `owner` role if the old or new role is `owner`.                                                           |
| `POST`            | `O/workspaces`                             | Create a Workspace and its `#general` Channel.                                                                                              |
| `PATCH`, `DELETE` | `W`                                        | Atomically patch name and default access, or delete with Organization Admin authority. Renaming advances affected Machine binding versions. |
| `POST`            | `W/archive`, `W/reopen`                    | Archive or reopen an additional Workspace.                                                                                                  |
| `GET`             | `W/memberships`                            | List explicit Workspace roles. `W/members` is the Human DM presence roster.                                                                 |
| `PUT`, `DELETE`   | `W/memberships/{account}`                  | Set or remove an explicit Workspace role.                                                                                                   |
| `GET`, `POST`     | `W/groups`                                 | List Groups with principal IDs and Machine grants (including the automatic flag), or create a Group.                                        |
| `PATCH`, `DELETE` | `W/groups/{group}`                         | Rename a Group or delete it and its grants.                                                                                                 |
| `PUT`, `DELETE`   | `W/groups/{group}/principals/{principal}`  | Add or remove a Group principal.                                                                                                            |
| `GET`, `POST`     | `O/invites`, `W/invites`                   | List active invites or mint an invite in that exact scope.                                                                                  |
| `DELETE`          | `O/invites/{invite}`, `W/invites/{invite}` | Revoke an invite in that exact scope.                                                                                                       |
| `GET`             | `/invites/{token}`                         | Rate-limited public preview. Unknown, revoked, expired, and exhausted links return `404`.                                                   |

Mint responses reveal plaintext only on the first successful commit (`201`). With `Idempotency-Key`, a retry of the same mint returns the invite ID without a token (`200`). Invite list and preview responses carry no secret, and invite responses use `Cache-Control: no-store`.

`GET /api/browser/auth/owlauth/config` returns the configured Application's enabled public login providers (`key`, `display_name`, `kind`, optional `brand`) and `email_proof_modes`. Core rate-limits this public endpoint by source, coalesces concurrent upstream fetches, and caches successful responses for 60 seconds. It returns `404` when OwlAuth is disabled or `503` when config cannot be fetched, with a five-second retry cooldown after an upstream failure. `/api/browser/capabilities` does not depend on this fetch.

`POST /api/browser/auth/owlauth/login` accepts optional `return_to`, `provider_key`, and `ui_locale` fields in its JSON body. The BFF forwards provider selection and language to OwlAuth Hosted Auth. Provider keys contain 1–64 ASCII letters, digits, periods, underscores, or hyphens. UI locales contain 2–35 ASCII letters, digits, or hyphens. Invalid options return `400 invalid_input`. The BFF seals the validated app-relative path with the pending state in the 10-minute handoff cookie and redirects there on successful callback. Only the configured app's consent page with valid query parameters and its invite page with a valid token shape are eligible. An absent or rejected path returns the browser to the app entry.

## Kanban

Browser and Machine Kanban paths are relative to `/api/browser/organizations/{org}/workspaces/{workspace}` and `/api/machine/organizations/{org}/workspaces/{workspace}`, respectively. Browser mutations require the session cookie, exact Origin, and CSRF proof. Machine requests use a Scoped PAT or an Agent credential with the matching Workspace permission; Machine transport credentials do not authorize Kanban. Writes recheck live authority under the governing transaction locks.

| Method                   | Path                                                                          | Operation                                                                                                                                           |
| ------------------------ | ----------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------- |
| `GET`, `POST`            | `/boards`                                                                     | List or create Boards.                                                                                                                              |
| `GET`, `PATCH`           | `/boards/{board}`                                                             | Read a Board or update its settings at the expected revision.                                                                                       |
| `GET`, `POST`            | `/boards/{board}/columns`                                                     | List ordered Columns or insert at an explicit position.                                                                                             |
| `PATCH`, `DELETE`        | `/boards/{board}/columns/{column}`                                            | Update or retire with Board and Column revisions; a retirement migration identifies the destination and affected Cards at their expected revisions. |
| `GET`, `POST`            | `/boards/{board}/cards`                                                       | List or create Board Cards.                                                                                                                         |
| `GET`                    | `/cards`                                                                      | List Workspace Cards.                                                                                                                               |
| `GET`, `PATCH`           | `/cards/{card}`                                                               | Read the Card, assignees, prerequisites, and open Blocking Gate; update its fields or apply an archive or reopen action.                            |
| `POST`                   | `/cards/{card}/moves`, `/cards/{card}/claims`                                 | Move to the specified Board, Column, and position, or claim work and receive the run fence.                                                         |
| `PUT`                    | `/cards/{card}/assignees`                                                     | Replace the assignee set and keep, select, or clear the execution Agent.                                                                            |
| `PUT`, `DELETE`          | `/cards/{card}/dependencies/{prerequisite}`                                   | Add or remove one prerequisite.                                                                                                                     |
| `GET`, `POST`            | `/cards/{card}/artifacts`, `/cards/{card}/comments`                           | List or create artifacts or comments.                                                                                                               |
| `DELETE`                 | `/cards/{card}/artifacts/{artifact}`                                          | Remove an artifact at the expected Card revision.                                                                                                   |
| `GET`, `PATCH`, `DELETE` | `/cards/{card}/comments/{comment}`                                            | Read one comment, or edit or delete it at the expected comment revision.                                                                            |
| `GET`                    | `/cards/{card}/activity`                                                      | Read append-only Card activity.                                                                                                                     |
| `POST`                   | `/cards/{card}/blocking-gates`, `/cards/{card}/blocking-gates/{gate}/resolve` | Open or resolve a Blocking Gate with `CardWrite` at the expected Card revision.                                                                     |

`{card}` and `{prerequisite}` accept a hyphenated UUID or a positive decimal Workspace Card number. Board, Column, and Card metadata patches supply the editable fields and their expected revisions. Column mutations return the new Board revision; artifact mutations return the new Card revision. Card mutations return the updated Card if the writer holds `CardRead`, or a receipt with `id`, `card_number`, and `revision` otherwise. Claim and gate creation also return the operation's `run_fence` or `gate_id`. A stale revision returns `409` with `current_revision`. Card and Column operations follow the [workflow and revision rules](04-kanban-state-machine-and-handoffs.md). Browser reads return `x-owlspace-replay-cursor` from the same snapshot as their results; pass it to `/events` without resource or event filters for the subsequent changes, including comments and gates. Inbox hints follow the committed writes.

Card creation accepts `priority`, `parent_card_id`, `milestone_id`, and `label_ids`, including when `source_channel_id` and `source_message_id` are supplied. The `action: update` patch preserves omitted fields, clears nullable references with `null`, and replaces `label_ids` as a set (`[]` clears it). Card projections include those fields and `completed_at`, `archived_at`, `updated_at`, `sub_cards_total`, and `sub_cards_done`. Use `GET /cards/{card}?include_archived=true` to inspect an archived Card; Card metadata and workflow writes require a live Card.

### Card lists and Saved Views

Bare `GET /boards/{board}/cards` returns live Cards in Column position, Column ID, Card position, and Card ID order. Bare `GET /cards` returns the same projection with Board ID as its first sort key. Neither applies a terminal age limit.

Supply `view_id=default` to resolve the exact Workspace or Board default, or `view_id=<uuid>` to execute a Saved View. A Workspace view on the Board route is scoped to that Board. A Board view on the Workspace route scopes to its anchor; a different Board on the Board route returns `404`. A view the caller cannot read also returns `404`. Browser list reads return an unfiltered `x-owlspace-replay-cursor` from the same repeatable-read, read-only snapshot as view resolution and Cards. Machine list reads return no cursor.

A list request can instead supply inline view parameters. Combining `view_id` with any inline parameter returns `400`. Encode `categories`, `priorities`, `label_ids`, `milestone_ids`, and `assignee_ids` as one comma-separated value per list (`form`, `explode: false`). Other filter parameters are `milestone_mode`, `assignee_mode`, `has_open_gate`, `dependency_state`, `include_archived`, and `completed_within_days`. Display parameters are `layout`, `group_by`, `sort_by`, and `sub_cards_mode`. [Saved View semantics](04-kanban-state-machine-and-handoffs.md#saved-views) are the same for stored and inline definitions.

### Catalogue, Saved View, and policy operations

| Method            | Path                                    | Surface          | Operation                                                                                  |
| ----------------- | --------------------------------------- | ---------------- | ------------------------------------------------------------------------------------------ |
| `GET`, `POST`     | `/milestones`                           | Browser, Machine | List or create Milestones.                                                                 |
| `GET`             | `/milestones/{id}`                      | Browser, Machine | Read a Milestone, including an archived definition.                                        |
| `PATCH`, `DELETE` | `/milestones/{id}?expected_revision=…`  | Browser, Machine | Edit or archive a Milestone.                                                               |
| `GET`, `POST`     | `/labels`                               | Browser, Machine | List or create Labels.                                                                     |
| `GET`             | `/labels/{id}`                          | Browser, Machine | Read a Label, including an archived definition.                                            |
| `PATCH`, `DELETE` | `/labels/{id}?expected_revision=…`      | Browser, Machine | Edit or archive a Label.                                                                   |
| `GET`, `POST`     | `/saved-views`                          | Browser, Machine | List visible views or create a view with `visibility`, `board_id`, and `definition`.       |
| `GET`, `PATCH`    | `/saved-views/{id}`                     | Browser, Machine | Read a visible view or edit its `name` and `definition` at the body's `expected_revision`. |
| `DELETE`          | `/saved-views/{id}?expected_revision=…` | Browser, Machine | Delete a view and clear all defaults pointing to it.                                       |
| `GET`             | `/saved-view-defaults`                  | Browser, Machine | Read the effective default at the optional `board_id` anchor.                              |
| `PUT`, `DELETE`   | `/saved-view-defaults/personal`         | Browser          | Set or clear the caller's personal default at the optional `board_id` anchor.              |
| `PUT`, `DELETE`   | `/saved-view-defaults/workspace`        | Browser          | Set or clear the Workspace default at the optional `board_id` anchor.                      |
| `GET`             | `/auto-archive-policy`                  | Browser, Machine | Read the Workspace policy under `Read`.                                                    |
| `PUT`             | `/auto-archive-policy`                  | Browser          | Replace `days` under `ManagePolicy`, comparing `expected_days`.                            |

Milestone and Label reads require Workspace `Read`; creation, editing, and archiving require `Write`. A writer without `Read` receives exactly `{id, revision}` for Milestone, Label, and Saved View writes. Personal Saved View mutations require the owning Browser session and `Read`. Machine Agents cannot discover or execute personal views. Workspace `Write` permits shared view creation and editing, and deletion by the original creator. Deleting another creator's shared view requires a Browser session with `ManagePolicy`.

An omitted `board_id` query parameter selects the Workspace anchor. A personal default can reference the caller's personal view or a shared view at exactly that anchor; a Workspace default requires a shared view and `ManagePolicy`. `PUT` supplies `view_id` and can compare the current stored default with `expected_view_id` (a UUID or `null` for no stored default). `DELETE` can compare the current stored default via the `expected_view_id` query parameter. Successful default writes return `204`. Conflicts return `409` and the `current_view_id`. Shared view and Workspace default changes emit a Workspace replay invalidation with payload `{kind, id, anchor, revision}`. Personal views and defaults emit no Workspace replay.

The Workspace policy uses `days: null` to disable terminal auto-archive. `POST /boards` and `PATCH /boards/{board}` accept `auto_archive_completed_days_override`: `null` inherits, `0` disables, and a positive value sets the Board threshold. Setting the override requires `ManagePolicy` and an omitted override on PATCH preserves the stored value. Replay can identify a system archive; callers cannot select the `system` actor.

### Explicit Card dispatch

Under either Workspace prefix, `POST /cards/{card}/dispatch` supplies `target_agent_id`, `expected_revision`, and `Idempotency-Key`. Core checks Card write and read admission, the target's dispatch grants, and Ready eligibility. The response carries `delivery_id`, or null if the selection committed but admission was suppressed. A retry returns the retained result. The `/claims` resource acquires a workflow claim; explicit dispatch selects an Agent and reserves its wakeup.

## Schedules and event triggers

The Browser and Machine Workspace prefixes share these routes. Reads require Workspace Read and visibility of the anchor. Browser writes use the session, exact Origin, and CSRF proof. Machine writes use an `all` Scoped PAT with Workspace write scope or an Agent credential with `AutomationWrite`. The `viewer` role and read-only PATs cannot write.

| Method                   | Schedule route                                                | Event trigger route                                                   |
| ------------------------ | ------------------------------------------------------------- | --------------------------------------------------------------------- |
| `GET`, `POST`            | `/schedules`                                                  | `/event-triggers`                                                     |
| `GET`, `PATCH`, `DELETE` | `/schedules/{schedule}`                                       | `/event-triggers/{trigger}`                                           |
| `POST`                   | `/schedules/{schedule}/pause`, `/schedules/{schedule}/resume` | `/event-triggers/{trigger}/pause`, `/event-triggers/{trigger}/resume` |
| `GET`                    | `/schedules/{schedule}/runs`                                  | `/event-triggers/{trigger}/runs`                                      |
| `GET`                    | `/schedule-runs/{run}`                                        | `/trigger-runs/{run}`                                                 |

Every mutation takes `Idempotency-Key`. Create returns `201`; other mutations return `200`. The response is `{id, revision}` from the mutation, stable on replay. A configuration update replaces the writable fields and supplies `expected_revision`. Pause, resume, and delete supply `expected_revision` alone. A stale revision returns `409`. An armed schedule advertises its deadline in `X-OwlSpace-Next-Wake-At`.

Both run histories accept an optional `limit` (1–100, default 50) and opaque `cursor`. They return `{runs, next_cursor?}` in descending `(created_at, id)` order. A Card-anchored run follows the current Card and its owning Board for visibility. A Board-anchored run follows its recorded Board. Configuration-scoped history also requires the configuration anchor to be visible.

A schedule has a `timing` object with `kind` and the corresponding `once_at`, `interval_seconds`, or `cron_expr` field. Dates use RFC 3339. See [admission and settlement](05-event-bus-wakeup-and-loop-guard.md#schedules-and-event-triggers) for selection, snapshots, and circuit pauses.

## Space Files and storage usage

The Browser and Machine API prefixes both expose the following routes under `/organizations/{org}/workspaces/{workspace}`. Browser writes and download issuance require the BFF mutation proof. Machine clients use an `all` Scoped PAT or a Workspace Agent Credential, subject to current file grants.

| Method   | Relative route                                          | Result                                                             |
| -------- | ------------------------------------------------------- | ------------------------------------------------------------------ |
| `GET`    | `/space-files`                                          | Active paths, optionally filtered by `prefix` and paged by `after` |
| `GET`    | `/space-files/by-path?path=…`                           | Path and current version; decode the query value once              |
| `GET`    | `/space-files/{path_id}`                                | Path and current version, or tombstone revision                    |
| `DELETE` | `/space-files/{path_id}?expected_revision=…`            | Tombstone the path and retire unpinned versions                    |
| `GET`    | `/space-files/{path_id}/versions/{version_id}`          | Live immutable version metadata, including historical versions     |
| `POST`   | `/space-files/{path_id}/versions/{version_id}/download` | Rate-limited issuance of a short-lived attachment GET URL          |
| `POST`   | `/space-files/upload-intents`                           | Reserve quota and return a PUT target                              |
| `PUT`    | `/space-files/upload-intents/{intent_id}/content`       | Stream verified bytes to local staging; local storage only         |
| `POST`   | `/space-files/upload-intents/{intent_id}/publish`       | Publish the verified bytes as a new immutable version              |
| `DELETE` | `/space-files/upload-intents/{intent_id}`               | Cancel the upload and release its reservation                      |
| `GET`    | `/usage`                                                | Workspace storage totals and effective limits                      |

Browser listings return `X-OwlSpace-Replay-Cursor` from the same snapshot, bound to `resource_kind=space_file`. Machine listings return the JSON projection. Paths in JSON are Workspace-relative, with literal percent characters. The [Space Files lifecycle](06-space-files-and-cli-access.md#publication-quotas-and-reads) defines quota reservations and publication fences. Deletion and cancellation remain available during an Organization write suspension, subject to current Workspace write authority.

`GET /api/browser/organizations/{org}/usage` requires a Browser session and `ReadUsage`. Chat usage includes available attachments in readable discussions and the caller's own live reservations across visible Workspaces. Chat pool and Organization-wide per-actor quota errors omit `current`.

For local storage, `GET /downloads/{token}` authorizes the request solely through the signed, expiring GET capability and sends an attachment with `nosniff` and `no-store`. S3 transfers use operation-specific presigned URLs directly against the payload store.

### Discussion attachments

`GET /api/browser/organizations/{org}/workspaces/{workspace}/attachments` lists visible metadata in descending `(created_at, id)` order. The page size defaults to 50 and accepts 1–100. Optional `owner_kind` selects `card_comment` or `channel_message`. Continue with the returned `next_cursor`, when present, and the same filter. Every page checks Workspace Read and filters owner visibility before selecting rows and the next cursor.

`GET` and `DELETE /attachments/{id}` and `POST /attachments/{id}/{download|preview|promote}` serve both Card comment and Channel message attachments under the same Workspace prefixes. The `owner_kind` discriminant selects `card_id`, `comment_id`, and `comment_revision` or `channel_id`, `message_id`, and `message_revision`. Metadata follows owner visibility. Deleted, expired, or evicted bytes yield `available: false`; unavailable payloads cannot be downloaded, previewed, or promoted.

Download and preview share the issuance rate limit. Local downloads use the cookieless capability route; inline preview requires eligible media on an S3 hostname isolated from the application. Promotion additionally requires write authority for the destination Workspace-relative Space File. Attachment metadata includes `can_delete` on both owner lists and the Workspace attachment page. It is true only when file storage is enabled, an attachment is available with a live owner, and the caller currently has Workspace Read and Write plus the owner's delete permission. Channel managers qualify for ordinary Channels; exact authors qualify while they can post. For comments, the original account or principal and humans with `ManagePolicy` qualify. The viewer text-posting exception does not apply. `DELETE` rechecks these conditions and the attachment retention cutoff under lock, even when the Organization is write-suspended. Use the current owner message or comment revision as `expected_revision`; a stale revision on an available authorized attachment returns `409`.

## Agent wakeup and claim

### Machine WebSocket

The Machine socket (`GET /api/machine/ws`) carries `wakeup` frames with `wire_version`, `delivery_id`, `attempt_generation`, `workspace_id`, `machine_id`, `target_agent_id`, `purpose`, and `claim_by`. Card offers carry `card_id` and `board_id`; Channel and DM offers carry `channel_id` and `thread_epoch`. Schedule and trigger offers also carry `automation_run_id`, the originating run ID, even without a Card anchor. Other offers omit this optional field. The frozen `route` selects `project` (Workspace project reference and authorized Machine mapping), `greenfield`, or `managed`. Resolve it using the [project routing rules](cli/project-workspaces.md#select-or-generate-a-project) before accepting. Offers exclude Card content, Board titles, message bodies, and DM participants. Core sends the frame to the target Machine and connection epoch through `POST /internal/ws/push`. Both Gateways return the assigned `X-OwlSpace-Carrier-Epoch` in the Machine upgrade response. Use that epoch on claim and fenced delivery requests; each reconnect has a new epoch.

The Machine-to-Core frames are `binding_ack`, `receipt`, and `not_accepted`. The two delivery frames carry `delivery_id` and `attempt_generation`. Both Gateways forward the frame with the authenticated carrier identity (Workspace, Machine, and connection epoch) to `POST /internal/ws/event`, the same route that carries `binding_ack`. Core checks the current carrier and the addressed attempt. A Gateway write confirms transport only; a durable receipt grants no claim or data access. A refusal includes `reason`: `capacity`, `draining`, `incompatible`, or `deferred`. For `deferred`, supply both `blocker_delivery_id` and `blocker_claim_generation`. Core parks the unaccepted Channel delivery behind the current matching attention lease for the same Channel and Agent. A refusal cannot displace an accepted or claimed attempt. See [delivery](05-event-bus-wakeup-and-loop-guard.md#delivery) for retries and settlement.

### Delivery HTTP

These routes are relative to `/api/machine/organizations/{org}/workspaces/{workspace}` and accept only the target Agent Credential. Core verifies it under the delivery transaction's authority locks. A Browser session, Scoped PAT, or Machine transport credential cannot access a delivery.

| Method | Relative route                     | Request and result                                                                                                               |
| ------ | ---------------------------------- | -------------------------------------------------------------------------------------------------------------------------------- |
| `POST` | `/deliveries/{delivery}/claim`     | Send `attempt_generation`, `carrier_epoch`, and `applied_binding_version`; get a bounded claim and authorized input.             |
| `GET`  | `/deliveries/{delivery}/input`     | Read Automation input, Card input, or a fixed Channel/DM range page under the claim fence.                                       |
| `POST` | `/deliveries/{delivery}/reconcile` | Send `attempt_generation`; get its current disposition without renewing it (`409 stale_delivery` if the carrier fence is stale). |
| `POST` | `/deliveries/{delivery}/renew`     | Send the claim fence and optional `running` evidence; renew the active lease.                                                    |
| `POST` | `/deliveries/{delivery}/report`    | Send the claim fence and optional `route_resolution` to record a running observation without renewing the lease.                 |
| `POST` | `/deliveries/{delivery}/complete`  | Send the claim fence, `terminal_operation_id`, and `succeeded` or `failed`; get terminal settlement.                             |

Claim validates the target, purpose, source, current binding snapshot, frozen route, and attempt. `binding_stale` includes `current_binding_version`; refresh the snapshot and revalidate the pinned route before retrying the same attempt. `routing_stale` ends that route's admission; only a new offer can resolve to a different directory. Do not start until the claim commits. A Card claim returns its authorized header and triggering source, with the parent Card, Milestone, Priority, Labels, and applicable gate and prerequisite summaries. Only work claims return `run_fence`. If the claim response was lost, reconcile to recover the fence and read the Card input again without a cursor. A Channel claim matches `thread_epoch` and fixes `(from_seq, to_seq]`, with hydrated linked Cards and available Chat File metadata. The first page admits up to 24 messages with a 192 KiB serialized message budget and always includes the first available message. A visible non-DM trigger appears once as `trigger_ref: { id, seq, revision }`; its body appears only in its sequence position. When the first message exceeds the budget, the page includes its reference in `messages`. Agents can recover referenced bodies using a revision-fenced detail read. Continuations admit up to 100 messages within an 8 MiB serialized message budget. Omit `cursor` to re-read the first page; use the previous page's `omitted_after_seq` to continue within the same range. Held reads recheck the current execution and claim fences and resource authority in one read-only snapshot, without taking Workspace or account locks. Already covered attention may return `redundant` with no lease.

The delivery claim fence carries `attempt_generation`, `claim_generation`, and the current `carrier_epoch`. Reconciliation reports `claimable`, `held_by_caller` (the current claim generation, expiry, and applicable work fence), or `terminal_or_superseded`. It never extends a deadline or reveals a successor attempt's lease. Terminal settlement retains the operation ID and request hash. Identical authorized replay returns the committed disposition; changing the operation ID or request after settlement conflicts. Stale fences cannot commit new writes.

Card writes separately require their normal authority, expected `revision`, and applicable `work_claim` `run_fence`. Delivery leases do not replace those fences.

An automation claim returns `kind: automation` with the configuration revision and snapshotted prompt or instructions. Schedule input identifies its schedule, run, and occurrence time; trigger input identifies its trigger, run, and source event. Live anchor summaries omit hidden related Cards, and deleted comments contribute no body. Use the same cursorless `/input` read to recover a held automation claim. Automation renewal, reports, and completion use the delivery claim fence and return no Card work fence.

Auth routes default to a 64 KiB JSON limit. Browser and Machine Card, Card comment, Channel message, and instruction writes accept up to 2 MiB of JSON. Browser Memory writes use the same 2 MiB envelope. Entity instructions are limited to 32,000 Unicode characters; see [Instructions and Memory](#instructions-and-memory) for namespace item limits.

## Channels, messages, and Card links

Channel and direct message routes use the [Browser and Machine Workspace prefixes](#kanban). Browser writes require session, exact Origin, and CSRF proof. Machine requests use an `all` Scoped PAT or an Agent Credential; a Machine transport credential grants no discussion access. Core rechecks write authority under the governing transaction locks.

| Plane   | Method                   | Relative route                                                 | Operation                                                                       |
| ------- | ------------------------ | -------------------------------------------------------------- | ------------------------------------------------------------------------------- |
| Both    | `GET`                    | `/channels`, `/channels/{channel}`                             | Discover readable Channels and DMs; read a Channel with explicit membership.    |
| Both    | `GET`, `POST`            | `/channels/{channel}/messages`                                 | Read in sequence order (`after_seq`, `limit`); post at `expected_thread_epoch`. |
| Both    | `GET`, `PATCH`, `DELETE` | `/channels/{channel}/messages/{message}`                       | Read one message, or edit or soft-delete it at the expected message revision.   |
| Both    | `POST`                   | `/channels/{channel}/messages/upload-intents`                  | Reserve a Chat File PUT for a post or edit, bound to its fence and key.         |
| Both    | `PUT`                    | `/channels/{channel}/messages/upload-intents/{intent}/content` | Stage verified bytes when using local storage.                                  |
| Both    | `DELETE`                 | `/channels/{channel}/messages/upload-intents/{intent}`         | Release the caller's reservation.                                               |
| Both    | `GET`                    | `/channels/{channel}/messages/{message}/attachments`           | List attachment metadata, including unavailable entries.                        |
| Browser | `POST`                   | `/channels`                                                    | Create a public or private Channel.                                             |
| Browser | `PATCH`                  | `/channels/{channel}`                                          | Update settings, set the project, make private, or archive at a revision.       |
| Browser | `PUT`, `DELETE`          | `/channels/{channel}/members/{kind}/{id}`                      | Set explicit human or Agent membership, or remove it.                           |
| Browser | `PUT`                    | `/channels/{channel}/read-cursor`                              | Advance the human's `last_read_message_seq`, including for viewers.             |
| Both    | `POST`                   | `/channels/{channel}/reset-thread`                             | Advance `thread_epoch` and append a New context divider.                        |
| Browser | `PUT`                    | `/agent-dms/{agent}`                                           | Idempotently open the caller's canonical DM.                                    |
| Browser | `PUT`                    | `/human-dms/{account_id}`                                      | Open the canonical Human DM and return its snapshot.                            |
| Browser | `GET`, `PATCH`           | `/channel-creation-policy`                                     | Read or set the independent `public` and `private` policies.                    |

The [Channel and DM authority](03-identity-permissions-and-privacy.md#channel-and-dm-authority) governs all projections and mutations. An Agent DM owner can change its project while exchange remains enabled. Opening a Human DM returns `200`; a self-DM returns `400`. If no pair exists, an unknown or non-rostered peer returns `404`. Reopening or posting to an existing Human DM returns `403` after either participant loses eligibility. Reads of retained history still require current `WorkspaceRead`. An epoch mismatch yields `409 stale_thread_epoch` with `current_thread_epoch`. Tools replying to a Channel turn use its claimed epoch; a stale reply cannot retry at the new epoch. An `Idempotency-Key` on create or edit replays the result for the same actor, Workspace, and request; a different request with that key returns `409`. A same-request replay rechecks current authority and Channel policy without rechecking the already-consumed message revision. Attachment writes supply the key used for the upload intents.

A Channel name contains 1–128 Unicode scalar values after trimming, and a topic contains up to 4,096 Unicode scalar values. Channel history returns `messages` in sequence order and `next_after_seq` when another page exists. Card comment lists return `{ items, next_cursor }` in ascending `(created_at, id)` order. Both default to 50 items and accept 1–100. Each response fits 2 MiB of serialized JSON, including the page envelope. A continuation resumes immediately after the last returned entry, including when bytes cut the page short.

List entries include an exact UTF-8 `body` prefix of up to 8,192 bytes, `body_bytes` for the full UTF-8 length, and `body_truncated`. Core aligns the prefix down to a Unicode scalar boundary without appending an ellipsis. Tombstones and thread dividers carry an empty prefix, length zero, and `body_truncated: false`. If an entry cannot fit alone because of relationships, it retains its identity, revision, and body projection and sets `metadata_truncated: true`; its full relationships remain on the detail route.

The Browser and Machine detail `GET` routes return the full body and metadata. Omit `expected_revision` to read the current revision or supply a positive revision to pin the read. Core checks current access, ownership, and visibility in the same snapshot before comparing revisions. A missing, hidden, or deleted entry returns `404`; a visible entry at a different revision returns `409 revision_conflict`. Stored discussion bodies and mention IDs share a 2 MiB budget, counting UTF-8 body bytes and 39 bytes per distinct mention ID. A Card comment body can be up to 1 MiB of UTF-8 text within that budget and the separate JSON write limit. The [Card title and link limits](04-kanban-state-machine-and-handoffs.md#structured-card-links) keep the full detail response within the Client's 16 MiB ceiling.

The Browser reads return an unfiltered `x-owlspace-replay-cursor` in the same repeatable-read snapshot as the response. Machine reads omit the header. Channel messages never enter Workspace replay.

Accept structured human and Agent mention IDs on messages. On message and Card comment create/edit, accept explicit `card_ids` and `card_numbers` and merge them with [Markdown references](04-kanban-state-machine-and-handoffs.md#structured-card-links). Supplying either explicit list replaces the explicit set using the supplied values; omitting both preserves that set. Explicit references must resolve to Cards readable to the actor in the same Workspace.

Accept `source_channel_id` and `source_message_id` together on Card creation. Authorize the source and `CardWrite` independently and create the `created_from_message` link with the Card. Filter Linked Discussions and `source_channel_message` by current access to the source even when the Card is readable. Hide unauthorized Channel titles, snippets, links, and provenance in Card responses, activity, replay, and webhook projections.

In the same authorized read snapshot, return distinct `linked_cards` summaries (`card_id`, `card_number`, `title`, `column_category`, `board_id`, `archived`) on messages and Card comments. Expose visible reference locations and provenance for inline and explicit-link rendering. Hidden Cards yield no descriptor. Card lookups by immutable ID or Workspace `card_number` resolve through the same authorization rules.

After commit, Core selects current authorized Browser carriers using Channel read rules. Public updates reach Workspace readers, private updates reach authorized members and administrators, Agent DM updates reach only the bound human, and Human DM updates reach only the two participants. The Gateway routes generic `channels` hints with no Channel ID, message ID, or content. A new Human DM message creates one peer Inbox `mention` notice with reason `human_dm_message` without an explicit mention. Edits, deletes, and idempotent replays create no additional notice. Inbox recipients receive an Inbox hint after their notices commit. A hint triggers an authorized refetch.

`ChannelSummary` and `ChannelSnapshot` include `can_send` for Agent and Human DMs. The flag reflects current text-posting authority in the read snapshot: caller Write (with the Browser viewer text-only exception for eligible Human DMs), active Organization status, and live exchange authority or both participants’ Human DM roster membership. An offline Machine does not disable an otherwise authorized Agent DM. Public and private Channels omit the field. Writes independently recheck authority under lock.

`reset-thread` takes `expected_thread_epoch` without an `Idempotency-Key` and returns a `MessageMutation` or `409 stale_thread_epoch`. A public or private Channel requires a manager; an Agent DM requires its bound human and active exchange authority. Human DMs cannot reset. The Machine route accepts only a human `all` Scoped PAT with Write authority.

## Workspace human roster

Browser `GET /members` under the Workspace prefix requires current Workspace read authority. It returns active accounts rostered through an active local membership or an Organization owner/admin role. Each account appears once with `account_id`, `display_name`, and `presence` (`online` or `offline`). An active local member also exposes their Workspace `principal_id` for Card assignment. `limit` ranges from 1 to 100 (default 50); `cursor` pages through account-ID order. The response returns `next_cursor` when another page exists.

The roster projects presence in the same read snapshot: an account appears online only when its `appear_offline` preference is false and it has at least one open, non-kicked Browser carrier in that Workspace. Roster entries carry no email, preference value, or carrier identity.

## Workspace event replay

`GET /api/browser/organizations/{org}/workspaces/{workspace}/events` requires current Workspace read authority. Supply `cursor` or a nonnegative `since_seq` to read after that position; omitting both starts at the retained watermark. Optional `resource_kind` and `event_type` selectors match exact values after trimming whitespace. `limit` bounds the number of rows scanned, from 1 to 100 (default 50).

A single read snapshot yields `pruned_before_seq`, `last_seq`, and visible `events` in sequence order. `next_cursor` advances through scanned rows even when filtering produces an empty page. `snapshot_cursor` starts after `last_seq` from the same read. An opaque signed cursor binds the account, Workspace, current authority, and selectors. An invalid cursor returns `400 invalid_cursor`; a position below `pruned_before_seq` returns `410 cursor_expired`, requiring a fresh authorized snapshot. Configure the same `OWLSPACE_INTERNAL_SHARED_SECRET` on all Core replicas to preserve cursors across requests and restarts.

Resource snapshots issue their starting cursor in the same database snapshot as the resource projection. For example, `GET /projects` under the Workspace prefix returns `x-owlspace-replay-cursor` for replay with `resource_kind=project`. `POST /projects` appends an audit-linked `project.created` event in the creation transaction, with the effective Workspace replay retention (30 days by default). Use the cursor from the resource response to resume; fetching the event log head separately can skip changes committed between reads.

## Inbox and personal notification settings

Inbox routes use `/api/browser/organizations/{org}/workspaces/{workspace}` and current Workspace read authority, including for [viewer personal state](03-identity-permissions-and-privacy.md#zero-seat-read-only-viewer-role).

- `GET /inbox` returns anchor groups, `next_cursor`, and `unread_group_count`. Select `category`, `done` (default false), `cursor`, or `limit` (1–100, default 50). Each group previews its five newest matching notices, sets `has_more_notices` when they do not fit, and uses the highest matching category even when its notice is outside the preview. The badge counts distinct visible active anchors with unread notices across all categories.
- `GET /inbox/notices` expands one anchor selected by `anchor_kind` and `anchor_id`. It returns `notices` and `next_cursor` using the same category, Done, and limit options. Both feeds recheck current resource visibility on every page. Their signed cursors bind the account, Workspace, authority, and filters; a notice cursor also binds its anchor.
- `POST /inbox/read`, `POST /inbox/done`, and `POST /inbox/reopen` take `notification_ids` (1–100 concrete observed IDs) and return `204`. They affect only the caller's currently visible rows. They leave chat cursors and gate outcomes unchanged.

`GET /api/browser/notification-preferences` and `PATCH /api/browser/notification-preferences` use the caller's account session independently of Workspace membership. The four Web Push toggles are `push_needs_action`, `push_mention`, `push_system`, and `push_update`. `appear_offline` controls the account’s visibility in Workspace presence and defaults to `false`. PATCH preserves omitted values. Browser mutations require Origin and CSRF proof.

Browser-only `GET /cards/{card}/follow` and `PUT /cards/{card}/follow` return the caller's personal follow state. PUT takes `{"state": "following" | "unfollowed"}` and requires `CardRead`, including for viewers.

Browser capabilities include `web_push_vapid_public_key` when Core enables Web Push. The signed-in account, including a viewer, manages its own device subscriptions through `/api/browser/push-subscriptions`:

- `GET` lists the current session's subscriptions as `{subscriptions: [{id}]}`.
- `PUT` takes `{endpoint, keys: {p256dh, auth}}` and returns `200 {id}`. Identical endpoint, account, session, and keys preserve the ID. Changing the binding generates a fresh ID. When Web Push is disabled, PUT returns `404`. If a concurrent sign-in replaces the verified session cookie after this request was admitted, PUT returns `409`.
- `DELETE {id}` returns `204` and removes only the matching subscription on the caller's account and session.

Writes require Origin and CSRF proof. Responses omit the endpoint and subscription keys.

### Outbound webhook management

The Browser API exposes `/webhooks` under both `/api/browser/organizations/{org}` (Organization owner or admin) and `/api/browser/organizations/{org}/workspaces/{workspace}` (Workspace `ManagePolicy`). Reads require a Browser session; writes also require exact Origin and CSRF. The Organization routes manage only its default registrations. The Workspace routes manage only registrations owned by that Workspace. Inherited default IDs and URLs are not disclosed by Workspace routes.

- `GET /webhooks` returns scoped `webhooks` and the supported `event_types`.
- `POST /webhooks` accepts `{url, signing_secret, enabled, event_types}` and returns `201` with the registration. Supply a 32-byte key as unpadded base64url. Event types must be nonempty, unique, and drawn from the [catalog](05-event-bus-wakeup-and-loop-guard.md#outbound-webhooks); Core stores them in sorted order.
- `GET /webhooks/{webhook}` returns a single registration. `PATCH` at the same path accepts `{expected_revision, enabled?, event_types?, signing_secret?}`. The URL is immutable; change the destination by creating a new registration. Responses omit signing secrets.
- `DELETE /webhooks/{webhook}?expected_revision=…` removes the registration and its history and returns `204`. A stale revision returns `409`.
- `GET /webhooks/{webhook}/deliveries` returns `{deliveries, next_cursor}` in `(created_at, id)` descending order. `limit` accepts 1–100 and defaults to 50. Core checks current authority on every page and binds the signed cursor to the caller, scope, registration, and grant. Entries expose `id`, `event_id`, `event_type`, `state`, `attempt_count`, `last_http_status`, `outcome_code`, `created_at`, and `finished_at`. History omits keys, request payloads, and receiver response bodies.

The Workspace `GET /webhook-inheritance` returns `{inherit_org_webhooks}`; `PUT` sets it with `{expected, inherit_org_webhooks}` and returns `409` if the current value differs from `expected`. Inheritance is on by default.

Requests that lack scope authority receive `403`; an authorized request for a registration outside that scope receives `404`. Organization write suspension blocks provisioning, updates, and inheritance changes after authorization and resource lookup. It permits reads and deletion. Provisioning and signing-key rotation require the deployment encryption key and return `503 webhooks_unconfigured` when it is unset.

## Channel Agent activity

Browser and Machine `GET /channels/{channel}` include `ChannelSnapshot.agent_activities` from the same authorized snapshot and current Channel epoch. Channel lists omit the projection; Human DM detail returns an empty array. Each entry contains `agent_id`, `status`, `delivery_id`, optional `reason`, `retryable`, and RFC 3339 `updated_at`. The projection exposes no runtime payloads or fences.

For each Agent, select the newest live reservation by reservation time and then delivery ID. A pending reservation is live for five minutes from its first offer, or, before an offer, from its reservation time or most recent unpark. Offered and receipted deliveries use their claim deadline; claimed deliveries use their execution lease. A parked delivery is live while its exact blocker claim remains live, including across a context reset. A live delivery reports `thinking` without a reason or retry offer.

Otherwise, only the latest reservation can report `failed`. A newer message in the epoch hides the failure, even after that message is deleted; edits preserve its sequence. Legacy rows without a failure sequence use message creation time compared with failure update time. Reasons are limited to `execution_lease_expired`, `claim_deadline_expired`, `delivery_deadline_expired`, `executor_failed`, and `executor_refused`. Only the first four are retryable.

### Channel delivery retry

Browser and Machine `POST /channels/{channel}/deliveries/{delivery}/retry` under the Workspace prefix take no body and require `Idempotency-Key` (1–255 characters). Use the Browser session, Origin, and CSRF proof or a human `all` Scoped PAT with Workspace write scope. The human needs current Channel read and target dispatch authority. An invisible or missing Channel, a Human DM, or a delivery outside the addressed Channel returns `404`. Viewers, Agents, and callers without dispatch authority receive `403`. Organization write admission is evaluated for the response after these authority checks.

Return `202 Accepted` with `{delivery_id}` for a new reservation. Core includes `X-OwlSpace-Next-Wake-At` for the scheduler. For a legacy failed row without a recorded sequence, retry admission treats the sequence as zero. For 24 hours the same authorized account and key replay the same result for the same Channel and parent, even after settlement. A key reused for a different parent or Channel returns `409`. A retry requires the latest reservation in a non-archived Channel's current epoch to be a retryable failure with no subsequent message and no existing retry child. Ineligible failures or stale source input return `409`, lost target authority returns `403`, and a reservation rate denial returns `429`. See [human retry semantics](05-event-bus-wakeup-and-loop-guard.md#human-retry) for range inheritance and Loop Guard behavior.

## Agent `notify`

Machine `POST /notify` requires an Agent credential and `Idempotency-Key`. Supply precisely one of these shapes:

- `{card_id, summary, title?}`: Card UUID or number, with current `CardWrite`.
- `{schedule_run_id, summary, title?, needs_attention?, fence}` or `{trigger_run_id, summary, title?, needs_attention?, fence}`: a live claim held by the authenticated Agent, with `attempt_generation`, `claim_generation`, and the current `carrier_epoch` for Gateway execution. Managed executors submit the same operation through their held claim capability.

A missing or multiple anchor, or `needs_attention` on a Card notice, returns `400`. A stale claim fence returns `409`. Success returns `200` and the operation `id`; replays return the original ID. The combined per-Agent burst limit returns `429` when exhausted. See [Explicit Agent notify](05-event-bus-wakeup-and-loop-guard.md#explicit-agent-notify) for visibility and recipients.

## Loop Guard settings

Organization owners and admins use `GET|PUT /api/browser/organizations/{org}/loop-guard-policy`. Workspace `ManagePolicy` holders use `GET|PUT /api/browser/organizations/{org}/workspaces/{workspace}/loop-guard-policy`. Both require an authenticated Browser session, and `PUT` also requires exact Origin and CSRF proof. A policy write supplies both `expected` and desired `policy` values; a mismatch returns `stale_loop_guard_policy` and the current overrides. Each `warning` and `hard_stop` is null for inheritance, `0` for off, or a positive threshold.

Use the existing Board and non-DM Channel `GET|PATCH` settings routes for their overrides. Their responses include `effective_loop_guard`: each threshold has a `value` and `source` (`system`, `organization`, `workspace`, `board`, or `channel`). The [inheritance and reset rules](05-event-bus-wakeup-and-loop-guard.md#loop-guard) govern automatic admission.

Authorized Card and non-DM Channel detail snapshots include `loop_guard_paused`, which is `false` before the first pause and after the pause is cleared. DM snapshots omit this field.

Under either [Workspace prefix](#kanban), `POST /cards/{card}/loop-guard/resume` requires human Card write authority. `POST /channels/{channel}/loop-guard/resume` requires a human manager of the visible non-DM Channel or a Workspace or Organization administrator with write authority. On the Machine plane these mutations use a human `all` Scoped PAT. Both return `204`, accept `Idempotency-Key`, and reset the streak; they do not dispatch or resolve a Blocking Gate.

## Chat File operations

Comment attachments use the [shared Chat File protocol](06-space-files-and-cli-access.md#chat-files). `POST /cards/{card}/comments/upload-intents` reserves bytes for a specific comment create or edit. Use the same `Idempotency-Key` on the comment operation and its intents. The response supplies a presigned PUT target or a local path, `PUT /cards/{card}/comments/upload-intents/{intent}/content`. `DELETE /cards/{card}/comments/upload-intents/{intent}` cancels the caller's intent. Comment create or edit with `upload_intent_ids` finalizes the payloads and the comment atomically.

`GET /cards/{card}/comments/{comment}/attachments` lists visible attachments. `GET /attachments/{id}` returns metadata, including availability; `DELETE /attachments/{id}` removes it at the expected comment revision. The opaque-ID routes use current owner visibility. An authorized tombstone reports unavailable; a caller without owner visibility receives no metadata. Usage excludes hidden attachments and reservations, and `quota_exceeded` omits `current` when it would disclose a hidden total.

`POST /attachments/{id}/download` issues a short-lived attachment URL. Local storage serves it without cookies through `GET /downloads/{token}` with `Content-Disposition: attachment`, `nosniff`, and `no-store`. `POST /attachments/{id}/preview` issues an inline allowlisted raster, audio, or video URL on an isolated S3 origin. Both URLs are bounded by the remaining retention period and share the download issuance limit. `POST /attachments/{id}/promote` copies the attachment into a revision-fenced Workspace-relative Space Files path.

## Board Agent and Card execution status

Card details and Card lists, including a Board’s Card list, expose the workflow category and a separate optional `task_status` from the authorized read snapshot. Report `queued` while the delivery is pending or the claim is starting, `running` on current evidence, `succeeded` or `failed` on committed settlement, `superseded` when the claim or delivery is fenced by a newer decision, and `unknown` when an unsettled invocation's progress cannot be established. A live claim’s observation is current while it is newer than one [execution lease window](05-event-bus-wakeup-and-loop-guard.md#delivery) and its carrier fence remains current. Include the visible delivery or run ID and Core observation time where available. If no task exists, omit the task status. A disconnected executor does not establish native stop.

Publish meaningful execution updates through the authenticated Agent report path and piggyback refresh on active lease renewals. Managed executors report under their authenticated claim path. Validate Agent, Workspace, claim generation and, for connected Machines, current carrier epoch. Reject stale reports. Observations do not advance the Card revision, grant authority, alter workflow rules, or publish raw runtime output, local paths, or native thread identifiers. Emit only [scoped invalidation ticks](05-event-bus-wakeup-and-loop-guard.md#execution-status-invalidation).

The Browser Workspace Machine binding, `GET /machines/{machine}/agents`, and `GET /machines/{machine}/agents/{agent}` return each non-removed `AgentRegistration` with independent `credential_active` and `owner_can_write` eligibility fields. These booleans report the current Agent credential and its owner's Workspace write authority. Transport `presence` is independent of both.

A local Machine is `offline` without an open, non-kicked Machine carrier. For a managed Machine, Core checks executor availability after closing the read transaction. `available`, `capacity`, and `draining` count as connected; an explicit offline response reports `offline`, and a missing executor or a five-second timeout reports `unknown`. A connected Agent is `busy` only if the read snapshot contains an unexpired claim visible to this caller; otherwise it is `online`. Hidden work does not change the projection. Presence and Card task status are advisory and never gate Card moves.

## Local project directory reporting and mapping

An authenticated Machine publishes its bounded directory list as `{name, path}` entries for its own Organization and Machine. The PWA reads entries for Machines visible in the selected Workspace. Workspace, Board, Card, and Channel settings select a logical project under their existing write permissions; writing an explicit Machine mapping also requires dispatch authority for the attached Machine. Paths originate on the Machine; a mapping can select a reported path but cannot supply a command line or grant file access. Automatic name matching and unmapped fallback follow the [project routing contract](cli/project-workspaces.md#select-or-generate-a-project).

A binding snapshot carries the current bindings, Workspace defaults, and mappings for the requesting Machine. Card, Board, and Channel selections are resolved in Core and the wakeup carries the frozen route. A local claim identifies the applied version; on a stale version refresh and recheck the pinned path before proceeding. A run can report `route_resolution: "greenfield_fallback"` to record a fallback on the current attempt. The report uses the live claim, lease and carrier fence. Omitted values and renewals preserve the observation; a new attempt starts without it. Task status can expose the resolution, which contains no local path.

## Machine enrollment and Agent registration

Browser Machine registrations report `owned_by_me` for the signed-in account. The flag describes ownership even when another account can read the registration as an Organization Admin.

The BFF issues a one-time Machine enrollment code for the approved Organization, Machine kind, and optional initial Workspace attachments. Return it once with `Cache-Control: no-store`; it expires after ten minutes. Machine API inspection and redemption use verified HTTPS (except explicit loopback development), a request body or dedicated credential field, and rate limiting. Inspection can return the Organization and approved attachment scope without consuming the code.

Redemption compares the expected Organization and intended Machine ID, rechecks live issuance authority and binding admission, then atomically consumes the code and creates the Machine with a long-lived Machine Credential. Return the secret once with `Cache-Control: no-store`. The Machine Credential remains valid until explicitly revoked, subject to current scope and owner authority. A retry after successful consumption does not recover the secret. If the response is lost, inspect the Machine by its intended ID, revoke the unusable credential or registration, and enroll again with a fresh code.

An authorized human uses the BFF to register an Agent directly beneath a Machine attached to the requested Workspace. Core checks the caller's live Machine and Workspace authority, records the scoped Agent principal with its supported delivery purposes, and returns its long-lived revocable Agent Credential once with `Cache-Control: no-store`. Store the returned credential on the Machine. The Machine Credential authorizes transport and configuration publication, not issuance of data-bearing Agent credentials. A managed extension uses the same scoped registration and authorization boundary. To replace a lost Agent credential, revoke it and explicitly issue a new one; do not replay registration to recover the secret.

Registering or removing an Agent advances the Machine's [binding version](05-event-bus-wakeup-and-loop-guard.md#binding-invalidations) once in the same transaction, even when the Agent is not the default. Removing the default Agent clears the selection in that same version. Revoking a credential without removing the Agent leaves the binding snapshot unchanged.

For a Local Machine, `POST /api/browser/organizations/{org}/workspaces/{workspace}/machines/{machine}/agents/connect-code` registers the Agent and returns `201` with its ID, expiry, and ten-minute, one-use `owls_aconn_` code. `POST` to `agents/{agent}/connect-code` requires an existing Agent without an active credential, and replaces any outstanding code. Both mutations use the human BFF session, exact Origin, CSRF proof, and the Machine owner’s current Workspace write authority. The response is `Cache-Control: no-store`.

`POST /api/machine/organizations/{org}/workspaces/{workspace}/agents/{agent}/connect-exchange` is rate-limited and accepts a Machine Credential and `{ "code": "…" }`. Core verifies the active Local Machine, attachment, live Agent without an active credential, and unexpired code issued to the current Machine owner with current write authority. It consumes the code and creates the credential atomically, returning `200` and `Cache-Control: no-store`. A used or invalid code does not return a credential. Existing direct registration and replacement endpoints remain available.

`MachineRegistration.workspace_ids` lists active attachments to non-deleted Workspaces in UUID order. Organization Admins see every such attachment; other callers see IDs only where they have active Workspace membership. Workspace-scoped Machine detail provides Cloud provider kind and scope without provider URLs, credentials, or other Workspace IDs.

## Cloud managed Agent APIs

The Browser API exposes the following resources for [BYO cloud managed Agents](07-daemon-and-agent-integrations.md#byo-cloud-managed-agent-services). `O` and `W` are the Organization and Workspace prefixes under `/api/browser`. Browser reads use the current session; mutations also require exact Origin and session-bound CSRF proof. Credential issuance follows [BFF-only authorization](03-identity-permissions-and-privacy.md#cloud-managed-service-credentials).

| Method                 | Path                               | Operation                                                                                       |
| ---------------------- | ---------------------------------- | ----------------------------------------------------------------------------------------------- |
| `GET`, `POST`          | `O/cloud/connections`              | List or create provider connections and their carrierless Machines.                             |
| `PATCH`, `DELETE`      | `O/cloud/connections/{machine_id}` | Update connection settings or disconnect and revoke access.                                     |
| `GET`                  | `O/cloud/catalog/{machine_id}`     | Read the latest provider catalog with typed resource IDs and safe metadata.                     |
| `POST`                 | `O/cloud/refresh/{machine_id}`     | Verify provider access and refresh the catalog.                                                 |
| `POST`                 | `W/cloud/agents`                   | Register an unbound Workspace Agent on the attached BYO Machine and issue its Agent Credential. |
| `GET`, `PUT`, `DELETE` | `W/cloud/binding/{agent_id}`       | Inspect, bind or rebind, or unbind a registered BYO Agent.                                      |
| `GET`, `PUT`           | `O/cloud/webhooks/{machine_id}`    | Inspect ingress setup or set/rotate the provider signing secret.                                |

Create a connection with explicit `workspace_ids` in the default `selected_workspaces` mode. `all_workspaces` requires an empty `workspace_ids` input (`400 invalid_input` otherwise) and automatically attaches all active Workspaces. `PATCH` accepts an optional `workspace_scope`; entering the shared mode reattaches all active Workspaces, including previously detached ones. Returning to selected scope preserves current attachments. Connection responses include scope and the sorted IDs of current attachments to non-deleted Workspaces.

`POST W/cloud/agents` takes the target BYO `machine_id` and Agent registration fields. The Machine owner needs current Workspace write access and a live Machine attachment to that Workspace. The transaction creates an unbound Workspace Agent principal and its standard Agent Credential. The `201` response returns `agent_id`, the one-time `owls_agent_...` credential, and the absolute `mcp_url`, with `Cache-Control: no-store`. Dispatch remains disabled until the owner saves a verified binding.

After configuring Remote MCP on the provider, the owner uses **Refresh** to update the read-only catalog and then calls `PUT W/cloud/binding/{agent_id}` to save and verify the provider selection. `PUT` requires the same live Machine ownership and Workspace authority as registration. It checks that the Agent belongs to the connection, verifies the selected remote Agent and required runtime references against that connection's catalog, and verifies the [Remote MCP binding](07-daemon-and-agent-integrations.md#byo-cloud-managed-agent-services). A successful bind or rebind advances `binding_revision` and enables `work`, `attention`, and `automation` under the current grants. It does not re-issue the Agent Credential. Refresh alone changes neither bindings nor active provider contexts.

Connection and binding metadata report verification status and exclude stored secret values. A13N `base_url` accepts an absolute `http://` or `https://` URL with a host and no embedded credentials. The connector sends the API key only to the configured origin and does not forward it across redirects to other origins. Network egress and private-network containment are deployment policy; the connector performs URL syntax checks, not IP or DNS filtering.

### Cloud Agent webhook ingress

All three providers send to `POST /api/cloud-agents/webhooks/{machine_id}`. `cloud_service_connections` enforces a globally unique, server-generated, non-reused `machine_id` for BYO connections. Ingress resolves the owning `(organization_id, machine_id)` connection by that unique key before verification; it does not search across Organization-scoped Machine records.

Verify the Standard Webhooks HMAC over `webhook-id`, `webhook-timestamp`, and the raw body with the resolved connection's signing secret before parsing, enforcing the timestamp replay window. Deduplicate valid deliveries by `(organization_id, machine_id, webhook_id)` and correlate provider sessions and runs only within the resolved connection. Acknowledge after durable acceptance and arm immediate reconciliation via the Core scheduler. Duplicates are acknowledged without applying new effects. Events can arrive out of order; the payload cannot advance a Core lease, complete a delivery, or substitute for polling the provider.

## Deployment and API capability discovery

Both `GET /api/browser/capabilities` (for the embedded PWA) and `GET /api/machine/capabilities` (for `owlspace-client` and `owlspace-cli`) return a shared neutral deployment capability document. Wrappers contribute extension descriptors through [`CapabilitiesProvider`](10-pwa-ui-operations-and-tech-stack.md#extension-seams):

- `tenancy_mode`: `single_organization` in the open-source binary; `multi_organization` in multi-tenant wrappers.
- `auth_local_password` and `auth_owlauth`: enabled human authentication providers.
- `auth_local_signup` (Browser API): whether the deployment accepts public local email and password signup.
- `mcp_url` (Machine API, only when Remote MCP is available): absolute URL `<origin>/api/mcp` for [Server-side Remote MCP](#server-side-remote-mcp).
- `api_capabilities`: list of neutral API extension descriptors `{ id, base_path }` advertised by the deployment (empty in the open-source binary; wrappers register extension APIs mounted through `ExtensionRoutes`).
- `web_push_vapid_public_key` (Browser API, only when Web Push is configured): VAPID public key for opt-in device registration.
- `surfaces` (Browser API): caller-scoped UI navigation descriptors (`surface_id`, `scope` in `account | organization | workspace`, `slot`, `label`, `href`).
- `notices` (Browser API): optional active deployment banners (`notice_id`, `severity`, `message`, optional `href`, `dismissible`).

[First login](03-identity-permissions-and-privacy.md#composable-authentication-providers) in `multi_organization` exposes the ordinary team Organization and default Workspace once onboarding commits. The PWA hides Organization creation/switching in `single_organization` deployments and renders only surfaces, notices, and extension controls advertised for the current caller. `owlspace-cli` discovers optional extension commands through Machine capabilities and routes to the advertised `base_path`. If the deployment does not advertise the capability, the CLI returns `capability_unavailable`. Remote MCP clients discover authorized tools and Skills through MCP.

## Shared Gateway/Core contract

The Rust Gateway and Cloudflare Worker transparently proxy `/api/*`, the [OAuth discovery and consent routes](#oauth-21-for-remote-mcp), PWA HTTP, and deployment-registered extension routes to Core. Do not stream an upgraded client socket to the Core. Strip client-supplied internal routing headers, reject public `/internal/*`, and require a shared secret over private or TLS-authenticated transport for all internal calls. Only deployment configuration can supply the Gateway return route.

Browsers upgrade `GET /api/browser/ws?workspace_id={uuid}` with their BFF cookie and exact public `Origin`. Machines upgrade `GET /api/machine/ws?workspace_id={uuid}&generation={uuid}` with their Machine Bearer credential. `generation` is fresh per daemon process, while Core allocates a new connection epoch for every admission. Public ingress never dispatches the private `push` and `kick` routes; deployments provide a separate trusted ingress for callbacks.

| Internal endpoint                 | Direction                         | Semantics                                                                                                                                                                                                                                                                                                                                                                                                                                                                        |
| --------------------------------- | --------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `POST /internal/ws/auth`          | Gateway → Core                    | Validate requested Workspace, Machine bearer and daemon `generation`, or Browser session and Origin. Validate local scope and version or session; reserve the connection with `connection_epoch` and `gateway_url`. Return `{ kind, workspace_id, principal_id, machine_id?, epoch }` or `401/403`. Browser `principal_id` is its authenticated recipient identity; Machine `principal_id` identifies its Machine transport subject and grants no data access.                   |
| `POST /internal/ws/event`         | Gateway → Core                    | Confirm carrier registration with `ws_open`; forward Machine `binding_ack`, `receipt`, and `not_accepted` frames; report `ws_closed` for either kind. Validate the trusted Gateway and `(workspace_id, machine_id, epoch)` for Machines or `(workspace_id, principal_id, epoch)` for Browser lifecycle. Reject stale or revoked bindings.                                                                                                                                        |
| `POST /internal/ws/push`          | Core → Gateway                    | Push a Machine wakeup or `bindings_changed` control frame to `(workspace_id, machine_id, epoch)` or send a [Browser invalidation hint](#browser-invalidation-hints) to authorized Browser carriers in the Workspace. Return `200 delivered` for a socket write, `410 not_connected` or `epoch_mismatch` for a missing or superseded carrier, and retryable `503` for a matching carrier still opening. Browser fanout is best effort; `200` means at least one matching write.   |
| `POST /internal/ws/kick`          | Core → Gateway                    | Idempotently close matching Machine or Browser sockets after revocation, disablement, logout, Workspace Machine detach (`workspace_machines`), or epoch supersession. Scope the close to the affected epochs, including pending registrations, so delayed kicks do not close replacements.                                                                                                                                                                                       |
| `POST /internal/jobs/tick`        | Worker / `CoreSchedulerDO` → Core | Run [due jobs](08-storage-and-migrations.md#recovery-and-retention). Claim bounded batches with PostgreSQL `FOR UPDATE SKIP LOCKED` for schedule firing and `next_run_at` advancement, delivery, notification, binding invalidation, and kick attempts and retries, plus claim and lease expiry. Return `{ next_wake_at: timestamp \| null }`, with timestamps in UTC RFC 3339. A failed tick triggers bounded backoff; committed occurrence decisions are retried idempotently. |
| `POST /internal/jobs/maintenance` | Cron / operator → Core            | Run [low-frequency maintenance](08-storage-and-migrations.md#recovery-and-retention) (default every 6 hours): prune expired short-lived rows and terminal automation runs, process file and event cleanup, reconcile `workspace_usage`, and sweep due jobs. Return `{ next_wake_at: timestamp \| null }` so external schedulers can arm any remaining deadline via the earlier-only operation. Available in both hosted and self-host deployments.                               |

`--mode core` mounts the two job routes when its internal shared secret is configured. `--mode all` uses the internal scheduler. Both require `Authorization: Bearer <secret>`; missing or invalid credentials return `401`. An optional JSON `max_batch_size` applies to each cleanup batch or consumer (default 100, cap 1000); zero or invalid input returns `400`. Both return `processed` and `next_wake_at` (UTC RFC 3339 or `null`); Core job failures return `503`.

The Gateway installs the returned attachment in a pending state before sending `ws_open`, and holds application traffic until the Core revalidates the reservation and current authority and marks the carrier routable. While a matching epoch is pending, pushes either wait briefly for open confirmation or return retryable `503` instead of reporting the carrier absent, and kicks may close the pending socket immediately. If opening fails or authorization changed in the interim, the Gateway closes the socket; both sides drop stale frames at admission and before durable writes.

Browser `member_ids` addresses explicit, Workspace-scoped recipient identities: the Member ID for a local Member or a tagged account identity for an authorized human without local membership. Core binds each identity to the authorized BFF session and uses the same identity for socket admission and fanout. Every Browser push carries a nonempty `epochs` array of the exact open, session-valid carrier epochs. The Gateway delivers only to sockets that match both an addressed recipient and an addressed epoch. This routing identity confers no membership or Channel access.

The Gateway answers Machine keepalives locally, accepts no business frames from browsers, and keeps credentials, Card data, and session secrets out of socket attachments.

Every mutating Core route, including internal WS routes and MCP tool calls, returns `X-OwlSpace-Next-Wake-At` (UTC RFC 3339) when a committed mutation creates or advances a durable deadline or retry. Report the earliest affected deadline, including work due immediately. The Cloudflare Worker adapter consumes the hint on both internal and public calls and strips it from public responses. On `5xx` or timeout of a mutating Core call, arm a conservative fallback such as `now + 30s`: the mutation may have committed.

All scheduler paths use one atomic earlier-only arm operation: set the alarm if none is pending or if the requested time is earlier. There is no clear-alarm RPC. A tick returning `null` leaves any alarm armed concurrently in place. If the alarm handoff is lost after a commit, or a timed-out mutation commits after its fallback tick reads the schedule, the periodic maintenance sweep (`POST /internal/jobs/maintenance`, default every 6 hours) bounds recovery by sweeping due work and re-arming any remaining deadline.

`GET /api/machine/bindings` authenticates the Machine and returns its authoritative Workspace binding set with each `workspace_name`, applicable project mappings and Workspace defaults, Agent IDs and their desired runtime settings, and a monotonically increasing binding version scoped to the Organization and Machine. The `bindings_changed` frame contains the target version, with no binding list or credential. The snapshot and its version come from one authoritative read. The Machine sends `{ "type": "binding_ack", "binding_version": … }` over a current authenticated carrier for that same Machine; Core validates the epoch, version, and identity. Duplicate or lower ACKs do not clear a newer pending version. [Binding invalidations](05-event-bus-wakeup-and-loop-guard.md#binding-invalidations) own durability and retry.

One shared contract suite runs against Rust `--mode gateway` and local `wrangler dev` with a controllable Core fixture. Cover auth, rejected scopes, edge keepalives without Core traffic, successful and stale-epoch pushes, reconnect, duplicate events, pending-open/revocation races, targeted Browser invalidations, and close/kick isolation. Core integration tests exercise the same contract with PostgreSQL.

### Fleet discovery and instructions

Browser `GET /organizations/{org}/machines` (relative to `/api/browser`) lists the caller’s Machines, or all Organization Machines for an administrator. `GET /organizations/{org}/workspaces/{workspace}/machines` lists attached Machines visible under the same Fleet rules as the existing Machine detail route. These directories contain Machine metadata, without binding lists, credentials, or local paths.

Workspace `GET /projects` returns `projects` and `default_project_id`. `GET /machines/{machine}/project-directories` returns the reported directories and `mappings` (`project_id`, `path`) for the attached Machine, under the per-Machine Fleet read authority. Both Browser reads supply a same-snapshot `X-OwlSpace-Replay-Cursor` for `resource_kind=project`.

Under the Machine Workspace prefix, `GET /machines/{machine}/instructions` and `GET /machines/{machine}/agents/{agent}/instructions` return `{ instructions }`. A human `all` Scoped PAT needs Workspace Read and Fleet read authority. An Agent with Read may read only its own instructions or its parent Machine’s instructions. The Machine transport credential cannot read instructions.

### Fleet runtime configuration

Browser `PUT /api/browser/organizations/{org}/workspaces/{workspace}/machines/{machine}/agents/{agent}/runtime-config` replaces the [Agent's desired runtime settings](07-daemon-and-agent-integrations.md#runtime-configuration-and-observation). It uses the Agent instructions write authority, exact Origin, and CSRF. The body is a settings object; `null` or an empty object clears it. The `204` response carries `X-OwlSpace-Next-Wake-At` for the committed `bindings_changed` invalidation.

`PUT /api/machine/runtime-state` requires the Machine Credential. A report atomically replaces the Machine's detected harness list and updates each supplied Agent's effective settings and source (`local_override`, `remote_desired`, or `auto_detected`). Omitted Agents keep their last observation. Core stamps the report time and accepts Agents only from the reporting Machine's live Workspace bindings. The route returns `204`; suspended Organizations receive `403 organization_suspended`, and invalid settings or report bounds return `400`.

Both operations accept bounded, path-free adapter metadata and emit a content-free Workspace `BrowserWsHint` after commit. Existing Fleet reads expose `observed_runtime_capabilities` on Machine registrations and `desired_runtime_config` and `observed_runtime_state` on Agent registrations, subject to their existing read authority.

### Browser invalidation hints

`BrowserWsHint` carries `scope` and, for Workspace or Board invalidations backed by the public Workspace event log, `seq`. Private Channel, DM, and account-scoped hints such as `{ "scope": "inbox" }` omit `seq`; they neither send a placeholder nor allocate a public sequence. Public Channel messages also stay off Workspace event replay. After commit, Core sends the highest sequence per affected scope to currently authorized Browser carriers. Cross-Board changes use the Workspace scope. Hints carry no record data and trigger authorized Browser API refetches.

Core resolves `inbox` fanout strictly to the affected account's current authorized Browser carrier epochs in the Workspace. Private Channel and DM fanout uses the same [current resource checks](#channels-messages-and-card-links). After removing a human member from a private Channel, Core also sends `{ "scope": "channels" }` to that account's current Browser carriers in the Workspace so their views can discard revoked data. The hint omits the Channel ID and sequence. The Gateway forwards only to the selected recipients and epochs. An `inbox` hint cannot include `seq`. A missed hint is recovered by refetching on reconnect or focus.

A change between zero and at least one externally visible Browser carrier emits a content-free `{ "scope": "workspace" }` hint after commit. A second tab, redundant or already-kicked close, or carrier change while hidden does not emit a presence hint. Changing `appear_offline` emits the hint in active and archived Workspaces where the change flips visible presence.

## CLI

The [command contract](cli/commands.md) owns scope selection, supported command families, and machine-readable output. Local service control uses authenticated local IPC. A Machine Credential serves Machine transport and binding operations; Agent tools use the selected Agent Credential. A human may use a Scoped PAT with `surface = all` only on supported authorized API operations; BFF-only account, tenant-administration, and credential-issuance operations go through the BFF. [Remote MCP](#server-side-remote-mcp) has its own bearer admission rules. For component boundaries, see [enrollment and profiles](07-daemon-and-agent-integrations.md#enrollment-multi-organization-profiles-and-lifecycle), [self-upgrade](07-daemon-and-agent-integrations.md#self-upgrade), and [runtime integration](07-daemon-and-agent-integrations.md#runtime-integration).

`owlspace auth exchange` redeems a [one-time PAT exchange code](#bearer-admission) with the `owls_setup_` prefix from `--code`, the hidden prompt, or stdin over verified HTTPS without redirects (explicit development mode permits loopback HTTP). Store the PAT in an OS credential store or explicitly selected user-only local MCP configuration. Only explicit `--code` accepts the one-time exchange code in process arguments; keep long-lived PATs out of process arguments, and keep both codes and PATs out of URL queries, logs, and CLI output.

## Server-side Remote MCP

Core serves MCP at `POST /api/mcp` using [`rmcp` 3.x](10-pwa-ui-operations-and-tech-stack.md#implementation-selections), with `2026-07-28` as the primary stateless Streamable HTTP revision, `2025-11-25` stateless `initialize` compatibility (no `Mcp-Session-Id`), OAuth 2.1, and Final SEP-2640 Skills. The Rust Gateway and the Cloudflare Worker proxy the endpoint to any Core replica. MCP clients initiate requests to discover and use the API; Machine and Agent registration and [wakeup delivery](05-event-bus-wakeup-and-loop-guard.md#delivery) remain separate from MCP.

### Transport

- **[MCP `2026-07-28`](https://modelcontextprotocol.io/specification/2026-07-28/basic/transports/streamable-http) (primary):** uses stateless, self-describing Streamable HTTP requests without sessions. Core implements `server/discover`; clients may skip discovery. The proxy preserves `MCP-Protocol-Version`, `Mcp-Method`, `Mcp-Name`, and `Mcp-Param-*` when present. Core validates required headers against the request and rejects mismatches with `400 HeaderMismatch`.
- **[MCP `2025-11-25`](https://modelcontextprotocol.io/specification/2025-11-25/basic/transports) (compatibility):** clients can use the stateless `initialize` exchange with no `Mcp-Session-Id` allocation. Both revisions share the same tool, resource, prompt, and Skill handlers and support JSON responses and optional bounded, single-request SSE for progress and the final response. Mutating tools use JSON so Core can set the scheduler deadline header after commit. `GET` and `DELETE` on `/api/mcp` return `405 Method Not Allowed` with `Allow: POST`. Core does not provide resumable streams or long-lived push via `subscriptions/listen`. Every POST except a `2025-11-25` `initialize` supplies `MCP-Protocol-Version`.
- Core checks the HTTP authority and any supplied `Origin` against the configured public origin, returning `403` on mismatch. The Gateway strips client-supplied `X-OwlSpace-Internal-*`, `Forwarded`, and `X-Forwarded-Host` before forwarding. Core accepts `X-OwlSpace-Internal-Public-Host` only from the in-process Gateway or on a hop authenticated with the internal shared secret.
- A replica admits at most 32 simultaneous local MCP requests across their response lifetimes. `call_connector_tool` transfers to a separate 64-request pool after authentication and upload. Excess requests return `503` before execution with `Cache-Control: no-store`, `Retry-After: 1`, `X-OwlSpace-MCP-Admission: rejected`, and JSON `{ "code": "mcp_admission_rejected", "executed": false }`. POST bodies are limited to 1 MiB and 30 seconds of upload time (`413` for excess bytes, `408` for timeout). Serialized responses, including SSE, are limited to 2 MiB, and pages have at most 50 items.
- Release authentication and transaction connections before streaming. A lost response can leave a mutation's outcome unknown; use the owning operation's idempotency and reconciliation contract before retrying.

### Bearer admission

Each MCP POST presents `Authorization: Bearer <token>` with a Core-issued OAuth 2.1 access token, Scoped PAT, or Agent Credential. Browser session cookies and bare Machine Credentials cannot authorize MCP. Human onboarding follows three paths:

1. **OAuth 2.1:** An interactive MCP host follows the [OAuth discovery challenge](#oauth-21-for-remote-mcp) on `401 Unauthorized` and completes browser consent to obtain an access token.
2. **Fixed MCP API key:** Mint a Scoped PAT in PWA account settings and configure the client to send it directly as `Authorization: Bearer <token>` on `POST /api/mcp`. The key defaults to `surface = "mcp_only"`; the human can select `all` explicitly.
3. **One-time setup code:** Redeem the 10-minute PWA code with a rate-limited `POST /api/machine/pat-exchange` over verified HTTPS, using `owlspace auth exchange` or a direct POST for headless, SSH, CI, or other non-OAuth setups. Put the code in the request body. Core returns the newly minted Scoped PAT once with `Cache-Control: no-store`. A retry after consumption never reproduces the secret; if the successful response is lost, use the non-secret setup ID to identify and revoke the resulting PAT in account settings before generating a new code. This exchange stays outside MCP so unauthenticated MCP requests retain OAuth discovery and clients can provision credentials without passing secrets through model context.

On each request, enforce the [Scoped PAT surface constraint](03-identity-permissions-and-privacy.md#scoped-pats-and-exchange-codes): both `mcp_only` and `all` can call Remote MCP; only `all` can authorize eligible Machine API operations. Discovery, tool calls, prompt retrieval, and resource/skill reads are subject to [current principal authority](03-identity-permissions-and-privacy.md#two-permission-planes-and-rbac-evaluator). Bind pagination cursors to that authority. In `2026-07-28`, caller-scoped discovery, listing, and resource reads (including `skills/list` and `skills/get`) emit `cacheScope: "private"` and `ttlMs: 0`; proxies do not cache authenticated MCP responses.

MCP tools use the same Core Authorizer, QuotaPolicy, and [Loop Guard](05-event-bus-wakeup-and-loop-guard.md#loop-guard) as HTTP operations. Agent mutations authenticate with the Agent Credential and follow the same revision and work-fence requirements.

### OAuth 2.1 for Remote MCP

Core serves both the resource and its OAuth authorization server. An MCP POST with no accepted bearer credential returns `401 Unauthorized` with the [RFC 9728](https://www.rfc-editor.org/rfc/rfc9728.html) challenge `WWW-Authenticate: Bearer resource_metadata="<origin>/.well-known/oauth-protected-resource/api/mcp"`. If the request presented a rejected Bearer token, add `error="invalid_token"` to the same challenge; omit the error when no token was presented. A valid credential that lacks authority for an operation fails authorization instead of triggering OAuth discovery.

| Endpoint                                            | Contract                                                                                                                                                                                                                                                    |
| --------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `GET /.well-known/oauth-protected-resource/api/mcp` | RFC 9728 metadata for the exact resource `<origin>/api/mcp`; names the Core authorization server                                                                                                                                                            |
| `GET /.well-known/oauth-protected-resource`         | RFC 9728 metadata for the origin, with the same authorization-server issuer; MCP challenges point to the path-specific metadata                                                                                                                             |
| `GET /.well-known/oauth-authorization-server`       | RFC 8414 issuer and endpoint discovery; advertises `S256`, supported grants, `token_endpoint_auth_methods_supported: ["none"]`, the DCR endpoint, `client_id_metadata_document_supported: true`, and `authorization_response_iss_parameter_supported: true` |
| `POST /api/oauth/register`                          | Rate-limited Dynamic Client Registration (DCR) for compatibility                                                                                                                                                                                            |
| `GET {base_path}/oauth/authorize`                   | Validate the authorization request and redirect to the app's consent page or the registered client.                                                                                                                                                         |
| `GET`, `POST /api/browser/oauth/consent`            | Prepare or decide consent using the existing [BFF session and delegated authority](03-identity-permissions-and-privacy.md#mcp-oauth-delegation).                                                                                                            |
| `POST /api/oauth/token`                             | Exchanges an authorization code or rotates a refresh token (`authorization_code` or `refresh_token`) under the original client binding                                                                                                                      |
| `POST /api/oauth/revoke`                            | Revokes the presented token under its client binding; refresh-token revocation revokes the grant family                                                                                                                                                     |

Require an RFC 8707 `resource` value exactly matching `<origin>/api/mcp` on authorization, code exchange, and refresh. Authorization requires an `S256` PKCE challenge. Bind the single-use code to the client, approved grant, exact redirect URI, resource, and challenge; the token endpoint verifies those bindings and the PKCE verifier when consuming the code. Return the authorization server's `iss` in authorization responses and echo `state` when supplied. For refresh and revocation, verify the original client binding and its registered authentication method before applying rotation, reuse handling, or revocation. Token responses use `Cache-Control: no-store`. MCP access tokens are audience-restricted to that resource and cannot authorize Browser, Machine, or unrelated endpoints.

The authorization endpoint verifies `client_id` and `redirect_uri` before the other parameters. An untrusted destination receives `400` at the authorization server without a redirect. Once the destination is trusted, authorization errors return `303` to the client with `error`, `iss`, and any supplied `state`. Valid requests always return `303` to `{base_path}/oauth/consent` with normalized parameters. The app handles session and password changes there and uses the Browser consent API. Its preparation request requires `client_id`, `redirect_uri`, `response_type`, `code_challenge`, `code_challenge_method`, and `resource`; `scope` and `state` are optional.

Discovery advertises one OAuth wire scope, `mcp`. Authorization and refresh accept an omitted scope or `mcp`, and token responses report `mcp`. The token endpoint returns `400 invalid_scope` for an unsupported scope without changing credential state. Per-Workspace read and write bounds belong to consent and live Core authority.

For Client ID Metadata Documents (CIMD), fetch the HTTPS `client_id` URL under the [outbound URL policy](#outbound-url-policy) and cache successfully validated documents in a bounded cache with finite TTL. Require the document's `client_id` to equal the requested URL and the requested redirect URI to appear in the document. Consent prominently displays the parsed `client_id` hostname as the identity anchor; client-supplied names are supplementary. Never automatically fetch an external `logo_uri`, including through the browser.

DCR issues a client ID and accepts HTTPS redirect URIs and RFC 8252 loopback IP redirect URIs. Show the registered client label and selected redirect host on consent. CIMD and DCR enroll public clients with `token_endpoint_auth_method: "none"`. Bind token and revocation requests to the registered `client_id`. Match redirect URIs exactly, with the RFC 8252 loopback port exception at authorization only; bind the code to the resulting exact URI. These redirects are browser navigation, not Core outbound fetches.

DCR returns the persisted `grant_types`; an omitted field defaults to `["authorization_code"]`. CIMD uses the same default and keeps the intersection of the declared grants and the supported grants. Both registration paths require `authorization_code`. The token endpoint includes a refresh token only when the stored client registration also includes `refresh_token`; otherwise a refresh request returns `400 unauthorized_client`.

### Tools, resources, and prompts

Tools invoke Core application services directly and share their authorization, quotas, durable fences, and audit attribution. Responses include typed `structuredContent`; `ToolAnnotations` (`readOnlyHint`, `destructiveHint`, `idempotentHint`) are advisory and grant no authority.

`tools/list` always includes `list_workspaces`. It lists other built-in tools only when at least one bound Workspace admits the corresponding read, write, or automation action. `agent_notify` also requires an Agent Credential. Calls check current authority again in the target Workspace.

`tools/list` and `resources/list` return at most 50 entries with `nextCursor`. The `list_workspaces`, `list_columns`, `list_channels`, `list_schedules`, `list_event_triggers`, and `list_skills` tools accept `limit` and `cursor` and return `items` and `next_cursor`. The cursor authenticates the query and its live authorization and visibility snapshot; a mismatched cursor returns `Invalid params`. On `2026-07-28`, automation definition pages also include `cacheScope: "private"` and `ttlMs: 0` in `structuredContent`.

- **Cards:** `create_card`, `update_card`, `move_card`, `open_blocking_gate`, `resolve_blocking_gate`, and `add_card_comment` use Core Card permissions and revision fences. `list_columns` returns a Board’s current revision and its active Columns with their IDs, names, categories, positions, and revisions. `list_cards` exposes the same execution observation as `get_card`. `card_id` accepts a Card UUID or a Workspace-local `#number`. A work-claim mutation uses its `run_fence`; colleague gate operations use the Card revision.
- **Conversations:** `post_channel_message` and `edit_channel_message` apply the same [thread epoch, author, revision, structured mention, and Card link rules](#channels-messages-and-card-links) as HTTP. MCP conversation tools and attachment operations cover public Channels, private Channels, and canonical Agent DMs. Human DMs stay on the Browser API.
- **Discussion reads:** `get_channel_messages` uses the HTTP body projection and `next_after_seq`, with at most 50 entries. `get_channel_message` and `get_card_comment` return the current authorized body in UTF-8 fragments of at most 128 KiB. Start at byte offset zero or omit `byte_offset`. To continue, pass `next_byte_offset` as `byte_offset` together with the fragment's `revision`. Offsets must fall on Unicode scalar boundaries; a changed revision returns `revision_conflict`. Core compacts duplicate text as needed and checks the final serialized envelope against the 2 MiB MCP limit.
- **Files:** `get_space_file_download_url` and `get_attachment_download_url` issue short-lived, rate-limited download URLs. `promote_attachment_to_space_file` promotes an authorized attachment to a Workspace-relative path using the Space File revision and operation ID. MCP never reads arbitrary local Machine paths.
- **Agent attention:** `agent_notify` accepts only an Agent Credential and follows the [Agent `notify` rules](#agent-notify) for Card and automation anchors. For a carrierless `managed_service` automation claim, omit `fence.carrier_epoch`; Core checks the exact Workspace Agent and Machine, its owner's current write eligibility, and the matching live attempt, claim, and run anchor. Gateway-backed claims still require the current live `carrier_epoch`. This admission is specific to the notification tool.
- **Automation:** `list_schedules` and `list_event_triggers` return visible definitions. `create_schedule`, `update_schedule`, `set_schedule_state`, `create_event_trigger`, `update_event_trigger`, and `set_event_trigger_state` use `AutomationWrite`, current target dispatch grants, quota policy, and revision fences. State actions are `pause`, `resume`, and `delete`; run history stays on the Browser and Machine APIs.

Supply a retry key for `add_card_comment`, `post_channel_message`, `agent_notify`, and automation mutations as either the HTTP `Idempotency-Key` header or the optional tool argument `idempotency_key`. If both are supplied, they must match exactly. A conflict, a missing key, or a parsed key with leading or trailing whitespace returns `invalid_params`. Both forms use the same validation and Core deduplication. The JSON-RPC request ID does not serve as a retry key.

Authorized writes surface `quota_exceeded` with the Core quota fields and `organization_suspended` as structured tool errors. A mutation completes after its Core transaction commits. When that commit arms work, Core includes `X-OwlSpace-Next-Wake-At`; the public proxy consumes or strips the internal deadline header.

Resources expose authorized read-only Workspace, Board, and Card summaries, entity `instructions`, and bounded UTF-8 Space Files. Use the [download tools](06-space-files-and-cli-access.md#publication-quotas-and-reads) for large or binary files. The `handoff_card` prompt includes the authorized Card snapshot and a concise handoff checklist. `ServerInfo.instructions` points clients to coordination Skills. MCP Apps, server-initiated sampling, and stateful `resources/subscribe` are outside this surface.

### SEP-2640 Skills

Advertise the `resources` capability and `io.modelcontextprotocol/skills` in `ServerCapabilities.extensions` under the Final [SEP-2640](https://modelcontextprotocol.io/seps/2640-skills-extension) specification. `skills/list` returns authorized entries in deterministic URI order with authority-bound cursor pagination (up to 50 entries per page); `skills/get` returns the same entry by canonical `SKILL.md` URI. `resources/read` serves the exact bytes of each manifest-listed file on demand.

Each entry supplies the JSON representation of the exact YAML `frontmatter` and a complete static `resources` manifest, including `SKILL.md` and every supporting file once. Each member carries `uri`, raw byte `size`, and `digest` (`sha256:` followed by lowercase hex). Embedded files are at most 128 KiB and embedded Skill entries at most 32 KiB of serialized JSON; the server never advertises `resources: "dynamic"`. Each Core build embeds the baseline Skills and their canonical bytes, so same-build replicas produce identical SHA-256 digests without runtime Skill-content fetches. Static manifests let run-frozen clients such as `a13n-harness` and other SEP-2640-capable MCP clients verify Skills against their captured manifests. Wrappers register compiled Skills and authorized tools through [`McpExtensionProvider`](10-pwa-ui-operations-and-tech-stack.md#extension-seams).

Native discovery retains the embedded and extension `skill://<name>/SKILL.md` entries. Stored packages use `skill://organization/{organization_id}/{slug}/SKILL.md`, `skill://workspace/{workspace_id}/{slug}/SKILL.md`, or `skill://personal/{organization_id}/{slug}/SKILL.md`. Percent-encode each path segment of companion files. They supply the same frontmatter and complete file digests as embedded entries. `resources/read` uses a base64 blob when a stored file is binary or would exceed the MCP response cap as escaped JSON text. Native discovery includes Organization and Workspace packages for authorized humans and Agents and the caller’s Personal packages for humans.

## Skill packages

A Skill package contains a root `SKILL.md` with YAML `name` and `description`. The name supplies the slug: 1–64 ASCII lowercase letters, digits, or hyphens, with single hyphens only between alphanumeric characters. The description is nonempty and at most 1,024 characters. Expanded YAML frontmatter has a 256 KiB size budget for native MCP discovery. File paths are unique, relative, slash-separated UTF-8 of up to 256 bytes, with no empty, `.` or `..` segments, backslashes, or control characters. Each package has up to 256 files, each at most 512 KiB, and up to 4 MiB of decoded bytes in total. Package writes accept up to 16 MiB of HTTP JSON; use base64 for content whose JSON escapes would exceed that envelope. Each Organization, Workspace, or account’s Personal namespace holds up to 100 packages.

The package digest is lowercase SHA-256 hex. In UTF-8 byte order by path, hash each path length, path bytes, content length, and content bytes; both lengths are unsigned 32-bit big-endian integers. Wire files contain `path`, `content`, and `encoding` (`utf8` by default on input, or standard `base64`). Reads use `utf8` for ordinary text and `base64` for binary content, text with NUL bytes, or heavily escaped text that would inflate the JSON response.

### HTTP Skill API

Both `/api/browser/organizations/{org}` and its `/workspaces/{workspace}` prefix offer these paths. The Organization root accepts Organization and Personal scopes, and the Workspace prefix also accepts Workspace scope. An `all` listing returns every authorized package in the selected namespaces, including same-slug packages in different scopes. Mutations require exact Origin and CSRF proof, plus [namespace write authority](03-identity-permissions-and-privacy.md#personal-context-authority). A Personal package UUID is visible only to its owner.

| Method and path          | Behavior                                                                                                                                |
| ------------------------ | --------------------------------------------------------------------------------------------------------------------------------------- |
| `GET /skills`            | Lists summaries under `scope=organization\|workspace\|personal\|all` (default `all`).                                                   |
| `POST /skills`           | Creates `{scope, files}` at revision 1 and returns `201` with metadata and files.                                                       |
| `GET /skills/{skill}`    | Returns metadata and files by Skill UUID.                                                                                               |
| `PUT /skills/{skill}`    | Replaces `{files, expected_revision?}`, including a rename when the new slug is available. Returns the new revision, digest, and files. |
| `DELETE /skills/{skill}` | Hard deletes the package and files, and returns `204`. Accepts `expected_revision` as a query parameter.                                |

Duplicate slugs, quota exhaustion, and stale revision preconditions return `409`. The Machine API offers the two matching GET routes under `/api/machine/organizations/{org}/workspaces/{workspace}/skills`. Machine Credentials use the binding and owner ceiling; Human Scoped PATs must use the `all` surface. Agent Credentials use current Agent `Read` authority and supply `delivery_id` to access Personal Skills under [Personal Context authority](03-identity-permissions-and-privacy.md#personal-context-authority).

### Remote MCP Skill tools

`list_skills` accepts `workspace_id`, optional `scope` (`all` by default), `delivery_id`, `limit` (1–50, default 50), and `cursor`. It returns `{items, next_cursor}` with Skill summaries in scope order (Workspace, Personal, Organization), then ascending slug order within each scope. A page can contain fewer items to keep the serialized summaries within 128 KiB; `next_cursor` is `null` on the last page. Continue with the same Workspace, scope filter, and delivery. The signed cursor binds the query to live authority and, when supplied by an Agent, the active delivery claim generation. Each page reads the current authorized catalog.

`read_skill` accepts `workspace_id`, `scope` (`organization`, `workspace`, or `personal`), `slug`, optional `path` (default `SKILL.md`), and optional `delivery_id`. It returns the file’s content and encoding, all relative file paths, scope, slug, revision, and package digest. Binary content or text whose JSON escaping would exceed the response limit uses base64. Agents requesting `personal` need a live eligible delivery. Humans read Organization and Workspace packages and their own Personal packages under current authority.

Delivery claim and initial input reread include `context.skills` for the effective set of visible packages, each described by `scope`, `slug`, `description`, and `digest`. Resolve collisions per slug as Personal > Workspace > Organization. Empty catalogs are omitted. Cloud turns prioritize claimed messages and continuation over the optional catalog.

## Connectors

Core supports `remote_mcp` over Streamable HTTP with `none`, `bearer`, `custom_headers`, or outbound `oauth2` authentication, and `composio` with `composio_oauth`. [Connector authority](03-identity-permissions-and-privacy.md#connector-authority) governs all access. An endpoint or authentication change requires new credentials for the selected endpoint. Browser reads expose presence, connection status, granted scope, token expiry, and configured-client presence; they never return tokens or client secrets.

### HTTP Connector API

Use `/api/browser/organizations/{org}/connectors` for Organization and Personal namespaces, or `/api/browser/organizations/{org}/workspaces/{workspace}/connectors` for all three namespaces. List with `GET` and `scope=all|organization|workspace|personal` (default `all`); create with `POST`. On `/{connector}`, `GET` returns metadata and tool summaries, `PATCH` updates configuration, and `DELETE` removes the Connector and its catalog. `PATCH` and `DELETE` require `expected_revision` and return `409` on conflict. A `PATCH` that preserves credentials during active OAuth token rotation returns retryable `503 connector_busy`. Mutations require Browser Origin and CSRF proof.

In both prefixes, `POST /{connector}/oauth/disconnect?expected_revision=N` requires the current positive `configuration_revision`. Missing or non-positive values return `400`; a mismatch returns `409 revision_conflict` without clearing or revoking anything.

`POST /{connector}/refresh` syncs a complete provider catalog. Remote MCP initializes the upstream client and reads every `tools/list` page. Creation with non-OAuth authentication can request this refresh with `refresh: true` after its write commits. OAuth Connectors refresh their catalog after authorization. The response reports the configuration and catalog revisions, status, and `tool_count` (the cached snapshot count). `needs_auth` hides cached tools from search and blocks their invocation until reauthorization. A failed refresh marks the Connector `error`, reports a safe diagnostic, and retains the last valid catalog. An enabled Connector with a retained catalog remains usable during a refresh error. Core accepts at most 4 MiB of response bodies across initialization and all catalog pages for one refresh. Each snapshot has at most 1,024 tools, 64 KiB per input schema, and 16 KiB of upstream instructions. Catalog text and JSON keys and strings must be free of U+0000.

`GET /api/browser/connectors/presets` returns the authenticated, static GitHub (Bearer), Linear (OAuth), and Notion (OAuth) presets. Creation and patch can save an optional `preset_key` for display. The Connector's explicit endpoint and authentication fields control runtime behavior.

### Outbound Remote MCP Connector OAuth

An enabled OAuth Connector without tokens reports `needs_auth`. `POST /{connector}/oauth/start` requires the same namespace write authority and browser mutation proofs as other Connector writes. It returns a single-use authorization URL and its expiry. Discovery and code exchange share the Core's Connector HTTP concurrency limit; a saturated start returns `503 connector_busy`.

Core sends an unauthenticated MCP `initialize` POST to the Connector endpoint and uses a Bearer challenge's `resource_metadata` URL when available. Otherwise it tries path-scoped, then root protected-resource metadata (RFC 9728). Core validates the advertised resource against the canonical endpoint and checks the issuer against RFC 8414 metadata or the OIDC discovery fallback. Discovery applies the deployment's Connector URL policy to each request and never follows cross-origin redirects.

Authorization requires PKCE S256. Core uses a configured `StaticOAuthClient` (`none`, `client_secret_basic`, or `client_secret_post`) or dynamically registers a public client. A static client's required `issuer` is the exact issuer identifier it was registered with, including any trailing slash. Protected-resource metadata must advertise that issuer. Authorization requests use the first available valid scope source: configured client scopes, the Bearer challenge, then `scopes_supported` from resource metadata. Authorization and token requests carry the canonical resource identifier.

`GET /api/browser/connectors/oauth/callback/{issuer_hash}` binds the response to the existing BFF session, the one-time state, an issuer-specific redirect URI, and the Connector configuration revision. `iss` must match whenever supplied and is required when the authorization server advertises it. Core rechecks write authority before exchange and before saving the credentials, then attempts a catalog refresh. Callback responses send `Cache-Control: no-store` and `Referrer-Policy: no-referrer` and redirect to account settings with `oauth=connected` or `oauth=error`.

`POST /{connector}/oauth/disconnect` clears tokens, pending attempts, and the catalog, retaining a configured static client. Catalog refresh and tool calls proactively rotate nearing-expiry access tokens when a refresh token exists. An upstream HTTP `401` invalidates the rejected OAuth token generation without replaying the operation. Calls that require authorization return `needs_auth` with `executed: false`. Refresh follows the [token rotation fence](08-storage-and-migrations.md#outbound-oauth-fences).

### Composio Cloud Connectors

Core calls the fixed `https://backend.composio.dev/api/v3.1` origin and API path using `x-api-key`, with redirects disabled. Under `/api/browser/organizations/{org}/connectors/composio`, `GET /config` returns `configured`, `configuration_revision`, and `updated_at`. `PUT /config` creates a key when `expected_revision` is absent and no key exists. Replacing a key requires its current revision. Core validates the proposed key with `GET /connected_accounts?limit=1` and checks the revision again before storing it. `DELETE /config` requires `expected_revision` and deauthorizes the Organization's Composio Connectors. The API key is write-only.

`GET /toolkits` passes optional `search`, `cursor`, and `limit` to one alphabetically sorted provider page. `GET /toolkits/{slug}` fetches metadata for one toolkit. Both return safe toolkit metadata, including whether the toolkit supports Composio-managed OAuth 2. Creation requires an Organization key and sets the canonical `/toolkits/{slug}` provider URL. The driver and toolkit slug are immutable. New enabled Connectors require authorization.

`POST /{connector}/oauth/start` requires a disconnected Connector and reuses the single enabled Composio-managed `OAUTH2` auth configuration for the exact toolkit. Multiple matches fail. If none exists and the toolkit supports managed OAuth 2, Core creates it and checks the returned toolkit, auth scheme, managed flag, and enabled status. A provider conflict triggers one re-read. Core saves the pending connected account and returns the provider Connect Link only at the exact `https://connect.composio.dev` origin.

`GET /api/browser/connectors/composio/callback` consumes one unexpired state bound to the Browser session and rechecks write authority. Core ignores callback status and account parameters and looks up the saved connected account. Verification requires the exact account, user, toolkit, and auth configuration IDs, `ACTIVE` status, and an enabled account. The callback responds with `303`, `Cache-Control: no-store`, and `Referrer-Policy: no-referrer`, redirecting to Account settings with `oauth=connected` or `oauth=error`. Keep Composio's project-level callback verifier disabled: this flow uses Connect Link's `callback_url` and verifies the account directly.

`POST /{connector}/oauth/check` repeats the same verification against the saved pending account when activation has not finished by callback time. A pending or mismatched account returns `409 needs_auth`. Verified completion advances the revision and records `connector.oauth.connect`. Core attempts catalog sync after committing the binding. An authorization rejection during that sync returns `oauth=error` or `409 needs_auth`; other sync failures leave authorization successful and the catalog available for manual refresh. `POST /{connector}/oauth/disconnect` clears the local binding, pending flows, and catalog with `connector.oauth.disconnect`, commits that change, then attempts revocation of the original upstream account outside the transaction.

Catalog sync reads the toolkit's exact `YYYYMMDD_NN` version before fetching tools. Every tool must match the toolkit and version and supply an object input schema. Missing schemas are fetched by slug at the same version within the shared 4 MiB budget. Tool calls send that pinned version, `arguments`, `user_id`, and `connected_account_id` to `POST /tools/execute/{tool_slug}` once. Core rejects reflected API keys of at least 12 bytes.

HTTP `200` with a boolean `successful` reports either a success or a safe tool error. HTTP `401` or `403` retires the current binding and returns `needs_auth` with `executed: false`. Verification and execution share a 50-second budget, with up to 45 seconds for execute. Core reports `executed: false` when execution was not dispatched. A dispatched request with a transport failure, ambiguous status, malformed response, or credential echo returns `code: outcome_unknown`, `executed: "unknown"`. An oversized upstream response also leaves execution unknown. A confirmed success keeps its structured result by compacting Core’s duplicate text when needed; if the resulting MCP envelope still exceeds its byte budget, Core returns `response_too_large` with `executed: true`. Core never retries an execution. Key changes and catalog commits follow the [Composio storage fences](08-storage-and-migrations.md#composio-storage-and-fences).

### Remote MCP Connector tools

`tools/list` advertises the five static Connector meta-tools when the caller currently has Workspace `Write` in at least one bound Workspace. Each invocation takes `workspace_id` and an optional `delivery_id`, then rechecks authority in the selected Workspace.

| Tool                       | Additional selectors                                                |
| -------------------------- | ------------------------------------------------------------------- |
| `list_connectors`          | Optional `scope`, `limit`, `offset`                                 |
| `list_connector_tools`     | Optional `scope`, `connector`, `detail`, `limit`, `offset`          |
| `discover_connector_tools` | `query`, optional `scope`, `connector`, `detail`, `limit`, `offset` |
| `describe_connector_tool`  | `scope`, `connector`, `tool`                                        |
| `call_connector_tool`      | `scope`, `connector`, `tool`, `arguments`                           |

`list_connectors` returns `{ items, total, next_offset }` ordered by Organization, Workspace, then Personal scope, followed by slug in byte order and ID. Core counts tools for the selected connectors in the same snapshot. All three list and search tools default to `offset: 0` and `limit: 50`, accept a limit of 1–50, and keep the structured JSON response within 128 KiB. `next_offset` is the requested offset plus the number of entries returned when more remain. An out-of-range offset returns an empty page with the same total.

Search ranks case-insensitive exact names first, then distinct keyword coverage. Whole words outrank substrings; within each tier the order is tool name, description, Connector slug, parameter name, parameter description. Parameters come from physical JSON Schema nodes without resolving references. Remaining ties use Organization, Workspace, Personal scope order, then Connector slug and tool name.

Summary entries contain `scope`, `connector`, `tool`, and a whitespace-collapsed description of at most 512 characters. Full detail includes the unabridged description, complete schema, and any annotations and server instructions. `auto` returns full detail only for a single exact match at offset zero whose complete response fits 16 KiB of serialized JSON. Page boundaries preserve whole entries. A full entry that cannot fit by itself returns an error. Missing or invisible lookups return `status: unavailable`, `code: tool_unavailable`, and `field: connector` or `tool`. Discovery returns an empty page; invocation returns `executed: false`.

A tool invocation makes one upstream attempt. If Remote MCP transport failure or timeout leaves execution uncertain, the result sets `outcome_unknown: true` and asks the caller to inspect external state before retrying. If a completed result exceeds the inbound MCP response budget, Core returns `response_too_large` with `executed: true` and the same retry guidance. Core reports audit-write failures through server logs while preserving the execution outcome. Connect, refresh, and call time are bounded to 5, 20, and 45 seconds respectively; Core reads at most 2 MiB per upstream HTTP response.

## Outbound URL policy

For CIMD fetches, [outbound webhooks](05-event-bus-wakeup-and-loop-guard.md#outbound-webhooks), and Web Push, parse the URL and require `https://` with a DNS hostname. For validation, normalize the parsed hostname for DNS case and a trailing dot. Reject literal IPv4 and IPv6 hosts, `localhost` (including its subdomains), and `.local` and `.internal` names. Disable redirects, set a short request deadline, and cap bytes read from the response. Do not resolve or pin IP addresses in application code. Deployments own DNS and network-level egress restrictions, including private and metadata network access.

## Instructions and Memory

Instructions guide Agent behavior; Core owns authorization and workflow. Core renders one XML document with an `<instructions>` root. Enabled items appear in Organization, Workspace, then eligible Personal order, with each namespace sorted by `(position, created_at, id)`. Nonempty entity instructions follow in Board, Column, Channel, Machine, and Agent order when those entities are applicable. An item is an `<instruction scope="…" id="…" title="…">` element; entity elements carry only `scope`. The renderer escapes attribute and text content. Empty selections have no XML document.

### Browser operations

Prefixes are `/api/browser/organizations/{org}` (Organization root) and `/api/browser/organizations/{org}/workspaces/{workspace}` (Workspace). Writes require exact Origin, CSRF proof, and [namespace write authority](03-identity-permissions-and-privacy.md#personal-context-authority).

| Namespace    | Collection path relative to `/api/browser`                 |
| ------------ | ---------------------------------------------------------- |
| Organization | `/organizations/{org}/instructions`                        |
| Workspace    | `/organizations/{org}/workspaces/{workspace}/instructions` |
| Personal     | `/organizations/{org}/personal/instructions`               |

- `GET` returns `items`, Unicode `total_chars` across all bodies, `max_items`, `max_item_chars`, `max_total_chars`, and `rendered` (enabled XML, or `""`). Items include `id`, `scope`, `title`, `body`, `enabled`, `position`, `revision`, and `updated_at`.
- `POST` accepts `title`, `body`, optional `enabled` (default `true`), and optional integer `position` (default `0`). It returns `201` and the created item, at revision 1.
- `PATCH /{item}` accepts `expected_revision` and at least one of `title`, `body`, `enabled`, or `position`. It returns `200` and the updated item with its incremented revision. An empty patch returns `400`.
- `DELETE /{item}?expected_revision=…` returns `204`. Stale revisions return `409 revision_conflict`; missing items return `404`. The audit operation is `instruction.create`, `instruction.update`, or `instruction.delete`.

A namespace holds at most 100 items and 64,000 body characters in total, counting disabled items. Titles and bodies must be nonblank, with at most 200 and 16,000 Unicode characters respectively. Browser writes accept up to 2 MiB of JSON. Quota exhaustion returns `422`.

In the same Browser prefixes, Memory uses these routes:

- `GET /memories/{scope}/files` lists file summaries in path order. `GET /memories/{scope}/file?path=...` returns the summary and text. The Organization root supports `organization` and `personal`; the Workspace prefix also supports `workspace`.
- `PUT /memories/{scope}/file` creates or replaces `{path, content}` and returns the saved file. With `create_only: true`, it atomically creates the file only if the path is absent; an existing path returns `409 memory_exists` without changing the file. `create_only` defaults to `false`; combining `true` with `expected_revision` returns `400`.
- `DELETE /memories/{scope}/file?path=...` deletes the file and returns `204`. Both PUT and DELETE accept an optional `expected_revision` that checks the file currently at that path. A stale precondition returns `409`; a read or delete of a missing path returns `404`.

Memory paths are relative UTF-8 of up to 512 bytes, with `/` separators and no empty, `.` or `..` segments, backslashes, or control characters. Files hold up to 256 KiB of UTF-8 text, up to 500 files and 8 MiB total per Organization, Workspace, or Personal namespace. The description is the first nonempty line, stripped of leading Markdown heading markers and whitespace and limited to 200 characters. A new file starts at revision 1. Replacing, editing, appending, and moving advance that file's revision.

### Remote MCP and delivery input

`owlspace://organization/{organization_id}/instructions`, `owlspace://workspace/{workspace_id}/instructions`, and `owlspace://organization/{organization_id}/personal/instructions` return single-namespace XML text or `""`. The Personal resource belongs to the calling human. The Machine Workspace `GET /instructions` endpoint and `owlspace instructions --workspace` use the Workspace XML in the existing `{ instructions: string }` response.

`get_instructions` accepts `workspace_id` and optional `board_id`, `column_id`, `channel_id`, `machine_id`, and `agent_id`, returning `{ instructions: string }`. Agents supply an active `delivery_id`; selectors must match it. Core derives the actual entities and [Personal Context eligibility](03-identity-permissions-and-privacy.md#personal-context-authority) from the delivery.

Item tools take `workspace_id`, `scope` (`organization`, `workspace`, or `personal`), and optional `delivery_id`:

- `instruction_list` lists all items, including disabled ones, with `id`, `title`, `body`, `enabled`, `position`, and `updated_at`.
- `instruction_create` takes `title`, `body`, and optional `enabled`. `instruction_edit` takes `id`, `old_string`, and `new_string` and replaces a unique, nonempty literal in the body. It requires both `Read` and `Write`.
- `instruction_update` takes `id` and at least one of `title`, `body`, `enabled`, or integer `position`. `instruction_delete` takes `id`.

Agents need an eligible active delivery to read Personal Instructions, and an owner DM or owner-authorized Schedule to mutate them. Agents cannot mutate Organization Instructions. The Browser item's limits also apply to MCP mutations.

Memory tools take `workspace_id` and `scope` (`organization`, `workspace`, or `personal`). Shared Memory and human Personal Memory need no delivery ID. Agent calls for Personal Memory supply `delivery_id` and require a live eligible claim. Reads require `Read`; mutations require `Write` and the applicable namespace role. Organization Memory mutations require an Organization Admin or Owner and are unavailable to Agents. `memory_file_edit` also requires `Read` because its match result depends on the existing text.

- `memory_file_view` lists the index, or reads a `path` with its revision, total line count, and optional inclusive 1-based `start_line` and `end_line` bounds.
- `memory_file_grep` searches case-insensitive literal text, with optional path prefix and bounded matching lines (default 20, maximum 100). Each result includes up to 512 characters around the match.
- `memory_file_create` requires an unused path. `memory_file_edit` replaces a unique nonempty literal substring; missing and ambiguous matches return the current revision in the tool error. `memory_file_append` appends on a new line or creates the file.
- `memory_file_move` renames to an unused path atomically. `memory_file_delete` deletes the file at `path`.

Create, edit, append, and move return a receipt with `path`, `revision`, `byte_len`, and `updated_at`. Use `memory_file_view` to read the file or its description.

### Claim-scoped context observations

MCP context tools have no `expected_revision` argument. A read with an eligible Agent claim records the enabled items returned by `get_instructions`, the items returned by `instruction_list`, the files listed or read by `memory_file_view`, and the files with returned matches from `memory_file_grep`. A full `instruction_list` records absence for previously observed items that are missing. Read of a missing Memory path records absence, including when the tool returns `not_found`. A context tool can replace duplicate JSON text in `content` with a short summary while retaining the full `structuredContent` and `isError` status. If the result still exceeds the transport response limit, the request returns `response_too_large` in JSON-RPC error details and leaves observations unchanged.

A claim-scoped mutation can write an unobserved target. When the target was observed, its current identity and revision must match. A mismatch returns `read_conflict` with the current content if it exists and the caller can read it. A repeated request remains in conflict until an explicit read refreshes the observation. Other tool errors such as `already_exists`, `no_match`, and `ambiguous_match` also include readable current content where available. An accepted mutation advances the observation in the same transaction, including absence after delete and both paths after move. Workspace calls without `delivery_id` and human calls do not participate. The [storage contract](08-storage-and-migrations.md#personal-context-storage) defines claim fencing and observation limits.

### Delivery input

Card, Channel, and automation input may include `context.instructions` as one XML string, plus the effective Skill catalog, Memory summaries, and visible ready Connectors. Each `context.connectors` entry contains `scope`, `slug`, `title`, `description`, and `tool_count`. The projection retains a whole-entry prefix in scope and slug order up to 32 KiB of serialized JSON. Personal entries follow the live delivery source’s [Connector authority](03-identity-permissions-and-privacy.md#connector-authority). The XML projection caps each namespace or entity layer at 16 KiB, counting escaped bytes and tags. Item blocks are included whole; an oversized entity's text is shortened at a character boundary before escaping. The local executor and Cloud Driver pass the XML string through unchanged. Empty context fields are omitted.

A Memory summary includes a UTF-8-safe prefix of `MEMORY.md` up to 16 KiB and a `truncated` flag when the file exists, plus up to 100 other files in path order with descriptions. Apply the same Personal Context rule on claim and when rereading the initial input page. Projection adds no authorization.

For local daemons, the Core-to-daemon claim or first-page delivery input response is the observation boundary. Later Channel pages carry no context and leave observations unchanged. Both the local daemon and Cloud Driver drop the Connector catalog first when optional context exceeds the turn budget. Cloud turns cap serialized input at 240 KiB and prioritize the delivery and continuation over optional context. The Cloud [submission input](07-daemon-and-agent-integrations.md#durable-delivery-and-reconciliation) records only context retained after this fit.

Next: [PWA, operations, and tech stack](10-pwa-ui-operations-and-tech-stack.md).
