# 05. Event bus, wakeup, and Loop Guard

PostgreSQL holds an append-only event log per Workspace. Allocate `seq` under the Workspace authority lock in the governing mutation transaction so a higher committed sequence cannot hide a lower uncommitted event. Events contain IDs, resource revision, actor kind and ID, causal context, and typed payload. Never reuse a sequence. Expiry removes an eligible prefix only.

Replay reads after an opaque principal- and scope-bound cursor in sequence order, under current visibility. Return the scanned-through cursor even when no row was visible. Snapshots and starting cursors share a database snapshot; `cursor_expired` or an authority change requires a fresh authorized snapshot. Browser WS ticks carry view-invalidation hints only; clients recover from missed signals through reconnect, focus, and explicit refresh.

## Two routing paths

| Path                          | Source and decision                                                                                                                                                                                              |
| ----------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Direct deterministic dispatch | Explicit assignment, dependency unblocking of assigned work, an actionable `@mention` or explicit dispatch, and both modes of routing to a designated Proxy Agent. Persist decisions under PostgreSQL authority. |
| Semantic rule evaluation      | An optional small-model router reads subscribed events and applicable Markdown rules, and proposes a bounded set of eligible Machine/Agent candidates from a server-supplied list.                               |

Work dispatch requires the current `ready` generation. An actionable mention binds the work to an authorized target under Card assignment permissions; an informational mention grants nothing. The optional router sees only approved fields under the rule owner's current scope and receives no credentials or tools. A proposed target outside the supplied candidates or an outdated event/rule revision is discarded. An owner must opt in before event content is sent to a configured model endpoint. No model is required for the direct path. Timeout or model failure leaves direct decisions and work state intact.

Every reservation validates its authorizer's current Group-to-Machine grant, idempotency, and the Guard. Work reservations additionally check the authorizer's scheduling and Card permissions, the target Agent's work grants, and current prerequisite eligibility. Persist the authorizer with the assignment or direct dispatch. Dependency unblocking uses that authorizer, not the principal that completed the prerequisite. Semantic rules use their recorded owning principal. If the governing grant is revoked, leave work available for explicit reassignment. Semantic routing enters the same transaction as direct routing; model output cannot grant permissions, change a Card, approve a gate, or bypass the Guard.

Notification reservations use the human who configured the Proxy Agent route as authorizer, verifying current human consent and delegated alert fields. Proxy Agent reservations grant no Card claims and skip work-eligibility checks.

```mermaid
sequenceDiagram
    participant C as Rust Core
    participant P as PostgreSQL
    participant G as Thin WS Gateway
    participant M as Machine daemon
    participant A as Agent runtime
    C->>P: Commit intent and reserve guarded delivery
    C->>G: Push delivery for current epoch
    G->>M: Forward wakeup frame
    M->>M: Persist deduplicated receipt
    M-->>G: Acknowledge receipt
    G-->>C: Forward acknowledgement
    M->>A: Invoke configured adapter
    A->>C: Claim once through the public API
    A->>C: Submit result with current run fence
```

## Delivery and Loop & Budget Guard

- Advance durable routing cursors with decisions and delivery rows. Deduplicate by source event, rule revision or direct action, and target. Reserve one live work wakeup per Card eligibility generation and coalesce redundant matches. An Agent claims the pinned reservation once, obtaining a bounded renewable run lease. Work changes require the current run fence and local authority.
- A delivery pins its target and has a stable ID, attempt generation, and bounded lease. A work reservation has a separate finite claim deadline that survives receipt acknowledgement. Retry transient failures with bounded backoff; dead-letter permanent or exhausted failures. Gateway `delivered` means socket write only; the Machine acknowledges a durable local receipt. On repeated delivery, acknowledge the current attempt without queuing another launch. On restart, resume receipts still pending invocation; recover an ambiguous launch only with an idempotent runtime. Otherwise report the failure without a blind rerun.
- An irrecoverable work delivery or expired claim deadline opens a Blocking Gate only while its reservation is current and unclaimed. An expired run lease can open one only for the current claim generation. Superseded failures record audit metadata without pausing newer work. [Demand-driven scheduling](10-pwa-ui-operations-and-tech-stack.md#demand-driven-scheduling-and-hibernation) resumes dispatch and expiry processing after Core scale-to-zero.
- The Core assigns `correlation_id` and `hop_count=0` at the root. Automated wakeups inherit the correlation, use the causing `event_id` as `causation_id`, and increment the hop count. Require a server-issued execution context on Agent mutations that can cause wakeups. Work claims and notification receipts bind that context to the Agent, purpose, and causal chain. An ordinary Agent Credential authenticates the caller but cannot start a fresh root dispatch; only a human may authorize a new root. A new request or channel cannot reset a chain. Retries reuse the existing context. Atomically enforce a finite hop cap, per-rule or target cooldowns, and Card, Agent, and Workspace rate limits. Settings can tighten hard bounds.
- Guard escalation cancels superseded automation and moves the affected Card to `blocked` with a `blocking` notification. If the Card is already gated, keep that gate and record the reason. Denials or failures in notification-only delivery affect that channel, never the Card category or existing gate. Exclude recursive escalation from Proxy Agent routing. Human resolution of a Blocking Gate starts a fresh correlation while retaining the old audit chain and respecting cooldowns and rates.

## Notification channels

Commit the inbox item, unread counts derived from inbox state, and channel delivery intents with the governing decision. Channels do not decide workflow state. Recheck the channel, recipient, and authorized payload on each attempt.

- **Native:** PWA inbox and board badges reflect unread state. Web Push is opt-in and carries a minimal notice; Card details come from the authorized inbox. Bind subscriptions to the human account, remove expired endpoints, and apply checked egress to subscription URLs.
- **Proxy Agent:** A human designates a trusted Agent with its consent and valid Group-to-Machine scheduling access. Send a notification-specific wakeup carrying an opaque alert reference with no Card claim. The Agent redeems the reference once for the delegated alert and a notification-purpose execution context, then can triage or forward via its own tools. It cannot inherit the recipient's data access or resolve a Blocking Gate. If routing is later revoked or fails, the native inbox remains authoritative.
- **Outbound webhook:** An authorized Workspace administrator or human configures a scoped HTTPS endpoint. Sign timestamp, event ID, and exact body bytes with HMAC-SHA256. Use bounded retries, stable event IDs, DNS and IP checks at connection time, and no redirects. Reject private, loopback, link-local, and deployment-internal destinations. Deliver only allowlisted fields; the endpoint receives no OwlSpace bearer or third-party chat credentials.

Next: [Space Files and CLI access](06-space-files-and-cli-access.md).
