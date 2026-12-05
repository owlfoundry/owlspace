# 05. Event bus, wakeup, and Loop Guard

PostgreSQL holds an append-only event log per Workspace. Allocate `seq` under the Workspace authority lock in the governing mutation transaction so a higher committed sequence cannot hide a lower uncommitted event. Events contain IDs, resource revision, actor kind and ID, causal context, and typed payload. Never reuse a sequence. Expiry removes an eligible prefix only.

Replay reads after an opaque principal- and scope-bound cursor in sequence order, under current visibility. Return the scanned-through cursor even when no row was visible. Snapshots and starting cursors share a database snapshot; `cursor_expired` or an authority change requires a fresh authorized snapshot. Browser WS ticks carry view-invalidation hints only; clients recover from missed signals through reconnect, focus, and explicit refresh.

## Direct deterministic dispatch

The Core reserves work when a Card with an explicit assignment enters `ready`, an assigned Card's dependencies unblock it, or an authorized caller makes an explicit dispatch or actionable `@mention`. Work dispatch requires the current `ready` generation, satisfied dependencies, the authorizer's scheduling and Card permissions, and the target Agent's work grants. An actionable mention assigns an authorized target; an informational mention grants nothing. Persist the authorizer with the assignment or dispatch. Dependency unblocking uses that authorizer. If a governing grant is revoked, leave work available for explicit reassignment.

Proxy Agent alerts also route directly to their configured target. The human who configured the route is the authorizer. Verify current consent and the scope of delegated alert fields. Notification reservations grant no Card claim and skip work eligibility checks.

## Schedules and event triggers

Humans and Agents co-manage Boards, Cards, schedules, and event triggers through the PWA, CLI, or MCP as their credentials allow. Creating, editing, or enabling automation requires the applicable Workspace actions, access to its scope and any anchor, and a Group-to-Machine dispatch grant for each configured candidate Agent in `target_agent_ids`. Standard [permission checks](03-identity-permissions-and-privacy.md) apply equally to targets on `local_daemon` and `managed_service` Machines. The Core evaluates time and event predicates; the target Agent interprets prompts and makes workflow decisions through authorized actions.

### Scheduled triggers

`schedules` store `once`, `cron`, or `interval` timing, an IANA time zone, an ordered list of candidate target Agents (`target_agent_ids`, 1 or more targets in priority order), a `prompt`, an optional `board_id` or `card_id` anchor, and the durable UTC deadline `next_run_at` (`TIMESTAMPTZ`). A `once` schedule has one occurrence; a `cron` schedule evaluates in its configured zone; an `interval` schedule uses elapsed time. Due processing deduplicates each occurrence into a `schedule_run` and advances or clears `next_run_at` in the same transaction as the firing decision. A committed earlier deadline wakes the [scheduler](10-pwa-ui-operations-and-tech-stack.md#demand-driven-scheduling-and-hibernation).

On a claim, the selected target Agent receives the prompt and authorized context. It can inspect boards, cards, schedules, and run histories, create or split Cards, update authorized Card content (appending a [content version](04-kanban-state-machine-and-handoffs.md#card-content-versioning)), assign and wake work Agents, notify humans, or report `succeeded` without touching a Card.

- Overlap defaults to `skip`: if the schedule already has an active run (including one awaiting delivery or claim), advance the schedule without queuing another run.
- Misfire defaults to `coalesce`: collapse missed occurrences into one firing and advance to the next future deadline. Apply the overlap rule to that firing as well.
- A configurable consecutive-failure limit pauses a recurring schedule and notifies its human administrators or owners. A successful run resets the count; skipped, coalesced, or `skipped_no_available_target` occurrences do not count as failures.
- Enforce the configured maximum active schedules and minimum recurring interval, supplied by `QuotaPolicy` in wrappers. Creating or editing a recurring schedule as an Agent emits a `non_blocking` notice to human Workspace admins or owners. `restricted` Workspaces can require human approval of the current Agent-authored revision before it can run.

### Event triggers

`event_triggers` subscribe to Workspace or Board Kanban events such as `card.created`, `card.moved` (optionally filtered by entry into a particular Column), `card.commented`, `card.comment_updated`, `card.comment_deleted`, `card.ready_unassigned` for newly eligible unassigned work, `card.prerequisite_reopened` when an upstream `done -> backlog` or `cancelled -> backlog` transition affects an `active` or `review` downstream Card, and `card.prerequisite_cancelled` when an upstream Card enters `cancelled` under a `done_only` dependency. Each trigger holds Markdown `instructions`, filters, and an ordered list of candidate target Agents (`target_agent_ids`, 1 or more targets in priority order). Record matching `trigger_runs` durably with the source event using event metadata; deduplicate by source event, trigger revision, and trigger ID. Replay by clients does not fire triggers. The selected target receives authorized event context (with cross-Board prerequisite details filtered under current visibility) and uses the same CLI or MCP actions as other Agents to inspect, steer/comment, split, assign, or otherwise coordinate work.

Enforce `max_active_event_triggers` per Workspace in the transaction that creates or enables an active trigger. Self-host sets the cap in local configuration; wrappers supply it through `QuotaPolicy`. Creating or editing an event trigger as an Agent emits a `non_blocking` notice to human Workspace admins or owners. `restricted` Workspaces can require human approval of the current Agent-authored revision before it can fire. Approval changes the firing authorizer, while each run inherits the source event's causal chain.

### Automation runs and failures

The principal authorizing the active configuration revision is the firing authorizer. Explicit human approval makes the approver the authorizer for that revision; the original author remains in audit history. Record the authorizer, configuration revision, ordered candidate list, selected target (`candidate_index`), and causal input on each run. Recheck the author's or approver's current grants, as recorded, and each candidate target Agent's current grants at firing and again before claim. If an approver loses authority, fail the firing without falling back to the original author. Recheck resource access at every action. Config changes fence unclaimed runs from superseded revisions; active runs remain subject to the existing authority and run fences.

**Ordered candidate fallback:** When firing a `schedule_run` or `trigger_run`, walk `target_agent_ids` strictly sequentially (`candidate_index = 0, 1, ...`) so at most one candidate is ever live for the run:

- Advance to the next candidate only when the current candidate is unavailable **before execution starts**: no active Machine WS carrier (for `local_daemon` or external WS `managed_service`), revoked grant, per-target Guard cooldown, `ManagedAgentExecutor::check_availability(...)` returning `Unavailable(reason)` (invoked asynchronously by `DrainWorker` / due-job dispatch strictly outside Workspace-locked firing transactions so wrappers preserve `organizations -> workspaces` lock order), or Gateway `410 not_connected` prior to any Machine receipt acknowledgement.
- Once a candidate acknowledges a durable receipt or claims the run, lock run ownership to that candidate; mid-execution timeouts or errors fail the run normally and never blindly fail over to a second candidate (preventing duplicate card splits or double dispatch).
- If every candidate in `target_agent_ids` is unavailable before execution, complete the firing as `skipped_no_available_target` without waking any Agent, without counting toward the schedule consecutive-failure circuit breaker, and without opening a Blocking Gate.

A run is bound to a Card when its schedule selects `card_id` or its triggering event concerns that Card. Under the Card fence, skip firings bound to a Card with an open Blocking Gate and supersede a bound run if a gate opens before it finishes. Skipped schedule occurrences advance timing without counting as failures. Runs not bound to the Card continue, but automated actions may not mutate a gated Card. Notification delivery remains independent of the gate.

Both run types reuse `deliveries`. The target claims the run with its own authority and receives a renewable run lease and server-issued execution context with `purpose = automation`. This lease identifies the automation run; it does not grant a work claim on the anchor Card. Actions that require a Card claim still require the current work fence. Completion records `succeeded` or `failed` for the matching run generation.

Dead-letter delivery, expired claim deadline, expired run lease, Agent-reported failure, and revoked authority fail the current run and emit a `non_blocking` alert through the configured [notification channels](#notification-channels). Failure at firing creates a failed run without waking the Agent. Failure handling and Guard denials on these paths do not change a Card's workflow, open a Blocking Gate, or undo committed Agent actions.

```mermaid
sequenceDiagram
    participant C as Rust Core
    participant P as PostgreSQL
    participant G as Thin WS Gateway
    participant M as Machine daemon
    participant A as Agent runtime
    C->>P: Commit guarded delivery and any automation run
    C->>G: Push wakeup for current epoch
    G->>M: Forward wakeup frame
    M->>M: Persist deduplicated receipt
    M-->>G: Acknowledge receipt
    G-->>C: Forward acknowledgement
    M->>A: Invoke configured adapter
    A->>C: Claim work or automation run through the API
    A->>C: Submit result with current run fence
```

## Delivery and Loop & Budget Guard

- Deduplicate each reservation by its durable source, applicable revision or direct action, and target. Reserve one live work wakeup per Card eligibility generation and coalesce redundant matches. Commit the delivery with its governing decision. Both work and automation runs have a finite claim deadline that survives receipt acknowledgement; the target claims once and obtains a bounded renewable run lease.
- A delivery pins its target and has a stable ID, attempt generation, and bounded attempt lease. Retry transient failures with bounded backoff; dead-letter permanent or exhausted failures. Gateway `delivered` means socket write only; the Machine acknowledges a durable receipt. On repeated delivery, acknowledge the current attempt without queuing another launch. On restart, resume receipts still pending invocation; recover an ambiguous launch only with an idempotent runtime. Otherwise report the failure without a blind rerun.
- An irrecoverable direct work delivery or expired claim deadline opens a Blocking Gate only while its reservation is current and unclaimed. An expired direct work run lease can open one only for the current claim generation. Superseded failures record audit metadata without pausing newer work. Notification and automation run failures follow their own delivery failure rules.
- The Core assigns `correlation_id` and `hop_count = 0` at the root. Automated wakeups inherit the correlation, link their `causation_id` to the causing event or run, and increment the hop count. An Agent mutation that can cause wakeups requires a server-issued execution context bound to the Agent, purpose, and causal chain. Retries reuse the context; a new request, credential, or channel cannot start a fresh root.
- A recurring schedule starts a fresh root on each firing only when its active configuration revision was authored or explicitly approved by a human. An Agent edit cannot carry approval forward from an older revision. An Agent-authored recurring revision that can run without human approval fires as a child of its recorded authoring context. An Agent-created delayed `once` schedule records the creating context's `correlation_id` and `hop_count + 1` for its firing.
- Reject creating, enabling, or modifying a schedule or event trigger inside any execution context originating from a schedule or event trigger by default. Propagate the automation origin through descendants even when a child has a different execution purpose, such as a direct work claim; switching to CLI, MCP, or a plain Agent Credential does not lift it. An authorized human Workspace administrator may explicitly opt a specific Agent principal into `allow_automation_edits` (requiring step-up verification and mandatory human-authored scope `instructions` describing the permitted automation edits); even when enabled, every Agent-authored schedule or trigger edit remains bounded by quota caps, `hop_count` propagation, human-admin `non_blocking` notices, and no self-approval of fresh-root recurring revisions.
- Event triggers exclude events authored by any of their own configured candidate target Agents by default (`actor_principal_id IN target_agent_ids`), preventing fallback candidates on the same trigger from recursively waking one another. Enforce per-`(card, trigger)` cooldowns, target cooldowns, the global hop ceiling, and Card, Agent, and Workspace rate limits atomically. Settings can tighten hard bounds; schedule limits provide a separate time-based bound.
- A Guard denial of a dispatch attempted in an automation-origin context leaves the Card unchanged. For other direct work, Guard escalation cancels superseded automation and moves the affected Card to `blocked` with a `blocking` notification. If already gated, preserve the gate and record the reason. Exclude recursive escalation from Proxy Agent routing. Human resolution of a Blocking Gate starts a fresh correlation while retaining the old audit chain and respecting cooldowns and rates.

## Notification channels

Commit the inbox item, unread counts derived from inbox state, and channel delivery intents with the governing decision. Channels do not decide workflow state. Recheck the channel, recipient, and authorized payload on each attempt.

- **Native:** PWA inbox and board badges reflect unread state. Web Push is opt-in and carries a minimal notice; Card details come from the authorized inbox. Bind subscriptions to the human account, remove expired endpoints, and apply checked egress to subscription URLs.
- **Proxy Agent:** A human designates a trusted Agent with its consent and valid Group-to-Machine scheduling access. Send a notification-specific wakeup carrying an opaque alert reference with no Card claim. The Agent redeems the reference once for the delegated alert and a notification-purpose execution context, then can triage or forward via its own tools. It cannot inherit the recipient's data access or resolve a Blocking Gate. If routing is later revoked or fails, the native inbox remains authoritative.
- **Outbound webhook:** An authorized Workspace administrator or human configures a scoped HTTPS endpoint. Sign timestamp, event ID, and exact body bytes with HMAC-SHA256. Use bounded retries, stable event IDs, DNS and IP checks at connection time, and no redirects. Reject private, loopback, link-local, and deployment-internal destinations. Deliver only allowlisted fields; the endpoint receives neither OwlSpace credentials nor third-party chat credentials.

Next: [Space Files and CLI access](06-space-files-and-cli-access.md).
