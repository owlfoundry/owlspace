# Domain Modeling and Naming

Use when a specification adds or reshapes concepts, schemas, identities, revisions, epochs, leases, lifecycle boundaries, or shared terminology. Read the owning chapter before assigning semantics to an existing resource or operation.

## Derive Models from Flows

Walk through representative create, update, claim, deliver, cancel, reconnect, revoke, and resume flows before selecting schemas or tables. For each operation, identify the durable authority, scope (`Organization` vs `Workspace`), lock order, and commit fence.

Define concepts, relationships, and authority before field lists. Separate independently changing values at the boundary that owns their lifecycle. Keep values together when they have no independent identity, lifecycle, authority, compatibility, or query value.

Persisted and public types describe domain facts. Routing hints (such as browser WebSocket invalidation frames), ephemeral connection state, and delivery receipts must stay clearly separated from durable authorization and state transitions.

## Canonical Terms and Types

Use one owning chapter, canonical model, and term for each concept; other documents link to it. Compare meaning before consolidating names: similar fields may represent distinct authority or compatibility boundaries (for example, Machine dispatch grants versus principal data/action grants, or `Organization` membership versus `Workspace` membership).

Names state what a concept is without repeating the project or module namespace. Preserve distinct identity domains in conceptual schemas even when serialized as strings or UUIDs (`organization_id`, `workspace_id`, `machine_id`, `principal_id`, `agent_id`, `card_id`).

Do not rename stable wire fields or SQL columns merely to improve internal phrasing once deployed. Any rename crossing public, durable, or independently released boundaries requires an explicit compatibility decision.

## Fence and Version Semantics

Keep the three fencing axes distinct across `spec/`:

- **`revision`**: optimistic concurrency on mutable workflow entities (Cards, Boards, Columns, files metadata). Stale writes return conflict.
- **`connection_epoch` / `generation`**: WebSocket carrier liveness and delivery routing on Gateway and Core. Stale epochs never overwrite newer carriers or deliver stale pushes.
- **`lease` / `attempt`**: durable execution and retry ownership for scheduled jobs, outbox delivery, and wakeup attempts. External side effects happen outside PostgreSQL transactions and commit results in a fresh fenced transaction.

## Model Review

Verify that representative flows fit the identities, every mutable table and join is properly scoped to its Organization or Workspace, and values change at the correct lifecycle boundary without relying on PostgreSQL session state, `LISTEN/NOTIFY`, or database business triggers.
