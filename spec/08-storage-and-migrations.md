# 08. Storage and migrations

Install `crates/owlspace-server/migrations/0001_initial.sql`, the clean baseline, into empty PostgreSQL 17. After first deployment, preserve applied files and append ordered migrations. Run SQLx migration under an advisory lock on a direct PostgreSQL connection. Check versions, checksums, and success before serving. Test an empty install and upgrades from deployed histories.

| Family                | Baseline relations                                                                                                                                                                    |
| --------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Human identity        | `accounts`, `identity_bindings`, `bff_sessions`, `personal_access_tokens`, `projection_revisions`, `webhook_receipts`, `identity_merge_operations`                                    |
| Permissions           | `organizations`, `organization_members`, `workspaces`, `members`, `principals`, `workspace_invites`, `groups`, `group_principals`, `group_machines`, `role_grants`, `resource_grants` |
| Fleet and routing     | `machines`, `agents`, `machine_credentials`, `agent_credentials`, `enrollments`, `ws_connections`, `ws_kick_jobs`                                                                     |
| Work and instructions | `boards`, `columns`, `cards`, `card_dependencies`, `card_artifacts`, `card_activity`, `work_claims`, `blocking_gates`, entity `instructions` fields                                   |
| Replay and dispatch   | `workspace_event_heads`, `workspace_events`, `routing_rules`, `routing_cursors`, `routing_intents`, `deliveries`, `guard_counters`                                                    |
| Notifications         | `notifications`, `notification_preferences`, `proxy_agent_routes`, `push_subscriptions`, `outbound_webhooks`, `notification_deliveries`                                               |
| Files and usage       | `space_paths`, `space_file_versions`, `upload_intents`, `blob_gc_jobs`, `workspace_usage`                                                                                             |
| Operations            | `idempotency_records`, `audit_events`                                                                                                                                                 |

Every `workspace` carries `organization_id NOT NULL`. Use composite foreign keys containing Workspace ID for every Workspace-owned relationship. Card-to-Column also matches Board; Agent-to-Machine and Machine default Agent references must match. A principal maps to exactly one Member or Agent in the Workspace. Group membership and Machine grants are separate relations. Scope all joins and mutations explicitly, even for globally unique IDs. Enforce uniqueness of live claims, Blocking Gates, and active work reservations for their governing Card or eligibility generation.

## Transaction fences

- Lock affected account rows, then affected Organization rows in ascending ID when performing Organization mutations or Organization-wide quota checks, then Workspace authority rows in ascending ID, then resources in fixed order: principals, Groups, grants and credentials; fleet and connection epochs; Boards, Columns and Cards; files and `workspace_usage`; claims, gates, routing and delivery. Lock peers in ascending ID. Normal Workspace Kanban, event, and delivery hot paths skip the Organization lock. Serialize Workspace mutations, DAG changes, and `seq` assignment under the Workspace authority lock.
- Re-read effective authority, credential version, relevant revision, eligibility or run generation, and connection epoch before committing. Check claim deadlines and lease expiry against database time under the same fence; expiry processing rechecks the current deadline after taking the lock. Group/role changes fence pending work. Each scoped action, event, Card history entry, and necessary outbox or audit row commits atomically. Scope idempotency by principal, operation, and Workspace; reject reuse with a different request hash.
- Acquire external results outside locks. Workers claim in PostgreSQL, release locks, exchange with the Gateway, model, notification endpoint or payload store, then fence results with the original claim and still-current authority. Do not use database business triggers.

## Durable authority and disposable sockets

The Core runs on any replica with disposable disk; use managed PostgreSQL over TLS and R2 on hosted. Managed PostgreSQL deployments such as Neon use a transaction pooler for Core runtime traffic and a direct connection for SQLx migrations under the advisory lock. Runtime code uses no session-level state or `LISTEN/NOTIFY`. Hyperdrive is an optional verified connection path, with consistency-sensitive reads uncached. A self-host local filesystem backend needs a persistent volume and one owning Core instance. Use S3/MinIO for independently replaceable concurrent Core instances.

PostgreSQL records carrier kind, principal or Machine, Workspace, `gateway_url`, `connection_epoch`, and binding to the Machine credential version or BFF session. Machine connects supersede earlier epochs. Multiple Browser tabs each have a separately revocable connection record. Route only to configured internal Gateway addresses; do not take `gateway_url` from client input. Lost close events affect only advisory presence; authority remains fenced by connection epoch and credential version. A Machine `410` reconciles only the addressed epoch; a pending-open `503` is retried without retiring it. Store durable kick work with the revoking transaction; retry transient failures without affecting newer epochs. Hosted Gateway attachments and self-host socket maps are ephemeral and never replace these rows.

## Recovery and retention

Two PostgreSQL-backed contracts separate time-sensitive due work from low-frequency maintenance:

- `run_due_jobs() -> Option<next_wake_at>` drives bounded batches of due first attempts and retries for deliveries, notifications, and kicks, plus claim and lease expiry. The hot `DrainWorker` and due jobs share the same durable claim and attempt fences. Compute `next_wake_at` from the earliest remaining durable deadline, including work still due after a bounded batch and the expiry of in-flight attempts. Record a subsequent retry deadline in the same transaction that releases the attempt lease, so a concurrent tick always observes either the active lease deadline or the next retry deadline. `None` indicates no pending deadline.
- `run_maintenance() -> Option<next_wake_at>` runs at a low frequency (default every 6 hours). It physically prunes expired short-lived rows (`bff_sessions`, `idempotency_records`, `enrollments`, and expired `upload_intents` while releasing `workspace_usage.reserved_bytes`), advances `blob_gc_jobs`, prunes eligible contiguous `workspace_events` prefixes, reconciles `workspace_usage` against live versions and active intents, and runs `run_due_jobs()` to sweep any stranded due work and return its `next_wake_at`.

Hosted wakes on requests, scheduled deadlines, and the 6-hour maintenance sweep, without high-frequency idle polling. Short-lived token, session, and idempotency expiry is enforced lazily at query time, independent of physical pruning.

Expiry-ordered pruning claims eligible rows with `FOR UPDATE SKIP LOCKED`; visit dependent rows first and keep live references, unresolved dead letters, and dispatch input. Replay pruning advances its watermark atomically with deletion of an eligible contiguous prefix; stop at a locked boundary. Retain audit and Card activity independently.

Mark unreferenced payload keys under the same fence as publication, checking live upload intents and version references, and deduct deleted version bytes from `workspace_usage.stored_bytes` in the same transaction so quota is reclaimed immediately. After marking, a key cannot be published or reused; delete externally and retry interrupted deletes. Test restore of both PostgreSQL and payloads.

Next: [HTTP, WS, CLI, and MCP contracts](09-http-ws-cli-and-mcp-contracts.md).
