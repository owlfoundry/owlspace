# 05. Event bus, wakeup, and Loop Guard

PostgreSQL holds an append-only event log per Workspace. Allocate `seq` under the Workspace authority lock in the governing mutation transaction so a higher committed sequence cannot hide a lower uncommitted event. Events contain IDs, resource revision, actor kind and ID, audit correlation where applicable, and typed payload. Never reuse a sequence. Expiry removes an eligible prefix only.

Replay reads after an opaque principal- and scope-bound cursor in sequence order, under current visibility. Return the scanned-through cursor even when no row was visible. Snapshots and starting cursors share a database snapshot; `cursor_expired` or an authority change requires a fresh authorized snapshot. Browser WS ticks carry view-invalidation hints only; clients recover from missed signals through reconnect, focus, and explicit refresh.

## Direct deterministic dispatch

Subject to [Loop Guard](#loop-guard) admission, the Core reserves one direct `work` delivery for the selected [execution Agent](04-kanban-state-machine-and-handoffs.md#assignment-and-work-ownership) when a Card becomes eligible in `ready`, when it selects an execution Agent while eligible, or on authorized explicit dispatch. An explicit dispatch selects its target, adding the Agent to the assignees if needed under current assignment authority, and records the caller as authorizer. Reservation and claim check the current eligibility generation, dependencies, the recorded authorizer's Card and dispatch grants, and the target's work grants. Claiming the reservation atomically moves `ready -> active` and creates the `work_claim` and `run_fence`.

A Card marked for explicit human redispatch by [Abandon/Fence](04-kanban-state-machine-and-handoffs.md#work-claims-and-abandonment) cannot auto-dispatch or acquire another work claim before an authorized human explicitly dispatches it. Selection, dependency changes, eligibility rotation, and automation cannot clear this requirement. A successful explicit dispatch clears it in the same transaction that reserves fresh work under normal gates. A human can still move the Card to a non-work category normally.

An eligible Card with no selected execution Agent does not auto-dispatch. The Board prompts for selection; an authorized caller may explicitly dispatch or `@Agent` for attention. The `card.ready_unassigned` event means newly eligible with zero assignees, not merely no execution Agent. If a governing grant is revoked, leave the Card available for explicit reassignment.

Proxy Agent alerts (`purpose = notification`) also route directly to their configured target. The human who configured the route is the authorizer. Verify current consent and the scope of delegated alert fields. Notification reservations grant no Card claim and skip work eligibility checks.

## Card attention and steering wakeups

Card attention (`purpose = attention`) brings feedback to an Agent without assigning the Card or creating a work claim. The Board's `assigned_agent_attention` setting controls ambient updates:

- **Explicit `@Agent`** works in both modes on non-archived Cards. A new comment (`card.commented`) or a newly added mention in an edited comment (`card.comment_updated`) creates an immutable delivery per `(source_event_id, target_agent_id)`.
- **`only_mention` (default):** ordinary comments and silent content edits do not wake the execution Agent.
- **`all`:** a new or substantively edited comment or a new Card content version on `active` or `review` also wakes the execution Agent. Coalesce only undispatched ambient updates per `(workspace_id, card_id, target_agent_id)` to the latest input. When the same event explicitly mentions that Agent, reserve only the explicit delivery. `ready` has no ambient wakeup; its work claim reads current state.

Comment deletion does not directly wake an Agent. Configured [event triggers](#event-triggers) can match comment events, including deletion, independently of the Board setting. Both paths use the [Loop Guard](#loop-guard).

**Admission.** Exclude self-authored events (`actor_principal_id == target_agent_id`). Check the actor's Card visibility and `DispatchAction(machine_id, agent_id)` and the target's Card read access. Recheck both principals' current authority and target eligibility at claim, including the active Board policy and execution Agent for ambient updates and the current comment for explicit mentions. A removed mention or deleted comment cannot admit a pending mention claim. Read the current authorized comment when assembling the input.

**Blocking Gate.** While a gate is open, only an explicit `@Agent` from an authenticated human BFF session can reserve `attention`. Bind that delivery to the open gate ID. The target claims it with its Agent Credential. The [open gate](04-kanban-state-machine-and-handoffs.md#human-notifications-and-gates) limits Agent actions on the Card to reads and comments under current grants. Resolving or replacing the gate supersedes its clarification deliveries and leases.

**Outcome.** The target Agent claims a bounded attention lease and receives the authorized triggering input. An ungated attention turn may no-op, comment, attach artifacts, or take an authorized revision-fenced action under the [normal workflow rules](04-kanban-state-machine-and-handoffs.md), including a fresh work claim. When the target has a current work claim on the Card, the adapter coordinates the update through [live steer or interrupt-and-resume](07-daemon-and-agent-integrations.md#card-thread-binding-and-active-updates). Attention failure records a `non_blocking` notice to the triggering human or authorized Workspace admins without changing workflow state. The [Loop Guard](#loop-guard) governs admission denials. An unauthorized mention remains informational.

```mermaid
flowchart TD
    Ready["Eligible ready Card with execution Agent"] --> WorkGuard{"Loop Guard"}
    WorkGuard -->|"admitted"| Work["Reserve work"]
    WorkGuard -->|"denied"| WorkNotice["Keep ready; notify humans"]
    Work -->|"claim ready to active"| Active["Active work claim"]
    Active -->|"submit"| Review["Review"]
    Active -->|"finish"| Done["Done"]
    Done -->|"unblocks downstream"| Ready
    Active -->|"open gate"| Blocked["Blocked / human inbox"]
    Blocked -->|"human resolution to ready"| Ready

    Change["Card feedback"] --> Policy{"Attention input?"}
    Review -->|"feedback"| Change
    Policy -->|"explicit @ in either mode; blocked requires human BFF"| Authorize{"Authorized target and actor?"}
    Policy -->|"all: active or review comment/content edit"| Authorize
    Policy -->|"only_mention without @; deletion; other update"| Silent["No direct attention"]
    Authorize -->|"no"| Silent
    Authorize -->|"yes"| Guard{"Loop Guard"}
    Guard -->|"denied"| Notice["Non-blocking notice"]
    Guard -->|"admitted"| Claim["Claim attention"]
    Claim -->|"blocked"| Clarify["Read and comment only"]
    Claim -->|"no current work claim"| Turn["Separate attention turn"]
    Claim -->|"current work claim"| Handoff{"Coordinate by work fence"}
    Handoff -->|"live steer available"| Steer["Live steer"]
    Handoff -->|"live steer unavailable"| Resume["Interrupt and resume"]
    Steer -->|"incorporated"| Active
    Steer -->|"confirmed undelivered, claim current"| Resume
    Resume -->|"current work fence"| Active
    Steer -->|"confirmed undelivered, claim ended"| Turn
    Resume -->|"claim ended"| Turn
    Turn -->|"authorized fresh claim from ready or review"| Active
    Change -.->|"configured event trigger, including deletion"| Automation["Independent automation admission"]
```

## Schedules and event triggers

Humans and Agents co-manage Boards, Cards, schedules, and event triggers through the PWA, CLI, or MCP as their credentials allow. Creating, editing, or enabling automation requires the applicable Workspace actions, access to its scope and any anchor, and a Group-to-Machine dispatch grant for each configured candidate Agent in `target_agent_ids`. An Agent also needs the static [`allow_automation_edits` opt-in](03-identity-permissions-and-privacy.md#automation-authority), regardless of client. The Core enforces quota caps and sends a `non_blocking` notice to human Workspace admins or owners when an Agent creates, edits, or enables either definition. A private (`default_access = none`) Workspace can require human approval of the current Agent-authored revision before it runs; Agents cannot approve their own edits.

Both Machine kinds use the same admission rules. The Core evaluates time and event predicates; the target Agent interprets prompts and makes workflow decisions through authorized actions.

### Scheduled triggers

`schedules` store `once`, `cron`, or `interval` timing, an IANA time zone, an ordered list of candidate target Agents (`target_agent_ids`, 1 or more targets in priority order), a `prompt`, an optional `board_id` or `card_id` anchor, and the durable UTC deadline `next_run_at` (`TIMESTAMPTZ`). A `once` schedule has one occurrence; a `cron` schedule evaluates in its configured zone; an `interval` schedule uses elapsed time. Due processing deduplicates each occurrence into a `schedule_run` and advances or clears `next_run_at` in the same transaction as the firing decision. A committed earlier deadline wakes the [scheduler](10-pwa-ui-operations-and-tech-stack.md#demand-driven-scheduling-and-hibernation).

On a claim, the selected target Agent receives the prompt and authorized context. It can inspect boards, cards, schedules, and run histories, create or split Cards, update authorized Card content (appending a [content version](04-kanban-state-machine-and-handoffs.md#card-content-versioning)), assign and wake work Agents, notify humans, or report `succeeded` without touching a Card.

- Overlap defaults to `skip`: if the schedule already has an active run (including one awaiting delivery or claim), advance the schedule without queuing another run.
- Misfire defaults to `coalesce`: collapse missed occurrences into one firing and advance to the next future deadline. Apply the overlap rule to that firing as well.
- A configurable consecutive-failure limit pauses a recurring schedule and notifies its human administrators or owners. A successful run resets the count; skipped, coalesced, or `skipped_no_available_target` occurrences do not count as failures.
- Enforce the configured maximum active schedules and minimum recurring interval, supplied by `QuotaPolicy` in wrappers.

### Event triggers

`event_triggers` subscribe to Workspace or Board Kanban events such as `card.created`, `card.moved` (optionally filtered by entry into a particular Column), `card.commented`, `card.comment_updated`, `card.comment_deleted`, `card.ready_unassigned` for newly eligible unassigned work, `card.prerequisite_reopened` when an upstream `done -> backlog` or `cancelled -> backlog` transition affects an `active` or `review` downstream Card, and `card.prerequisite_cancelled` when an upstream Card enters `cancelled` under a `done_only` dependency. Each trigger holds Markdown `instructions`, filters, and an ordered list of candidate target Agents (`target_agent_ids`, 1 or more targets in priority order). Record matching `trigger_runs` durably with the source event using event metadata; deduplicate by source event, trigger revision, and trigger ID. Exclude events authored by any of the trigger's configured candidate Agents (`actor_principal_id IN target_agent_ids`). Replay by clients does not fire triggers. The selected target receives authorized event context (with cross-Board prerequisite details filtered under current visibility) and uses the same CLI or MCP actions as other Agents to inspect, steer/comment, split, assign, or otherwise coordinate work.

Enforce `max_active_event_triggers` per Workspace in the transaction that creates or enables an active trigger. Self-host sets the cap in local configuration; wrappers supply it through `QuotaPolicy`.

### Automation runs and failures

The principal authorizing the active configuration revision is the firing authorizer. Explicit human approval makes the approver the authorizer for that revision; the original author remains in audit history. Record the authorizer, configuration revision, ordered candidate list, selected target (`candidate_index`), and causal input on each run. Recheck the author's or approver's current grants, as recorded, and each candidate target Agent's current grants at firing and again before claim. If an approver loses authority, fail the firing without falling back to the original author. Recheck resource access at every action. Configuration changes fence unclaimed runs from superseded revisions. Active runs remain subject to current run authority and lease fences.

**Ordered candidate fallback:** When firing a `schedule_run` or `trigger_run`, walk `target_agent_ids` strictly sequentially (`candidate_index = 0, 1, ...`) so at most one candidate is ever live for the run:

- A candidate is unavailable before dispatch if a WS-routed Machine has no active carrier, the candidate lacks a live grant or registered `automation` support, it is rate-limited or in cooldown, or its managed executor returns `Unavailable`. For wrapper-managed execution, use `ManagedAgentExecutor::check_availability(...)` asynchronously during dispatch by `DrainWorker` or due jobs, outside the Workspace-locked firing transaction, preserving the `organizations -> workspaces` lock order. A wrapper-managed executor does not require a WS carrier. Once dispatch is offered, Gateway `410 not_connected` proves only the addressed send could not reach a carrier. A valid `not_accepted` closes only its matching attempt under the delivery fence. A later refusal cannot erase an earlier uncertain send.
- Before advancing, account for every prior live attempt. Require positive evidence that it did not durably accept or claim work, or that it was fenced before it could accept or start. Serialize the check, invalidation, and candidate advance with claim admission. A receipt already acknowledged by Core or a claim already acquired pins that candidate. A matching refusal closes an attempt with neither; a later local receipt does not reopen it. An uncertain socket write alone is neither a refusal nor proof that the daemon did not persist a receipt. When neither proof nor safe fencing is possible, retry or settle that candidate under the existing deadline; do not advance on uncertainty.
- If every candidate is unavailable before execution, settle `skipped_no_available_target` without an Agent wakeup, a consecutive-failure count, or a Blocking Gate.

A run is bound to a Card when its schedule selects `card_id` or its triggering event concerns that Card. Under the Card fence, skip firings bound to a Card with an open Blocking Gate and supersede a bound run if a gate opens before it finishes. Skipped schedule occurrences advance timing without counting as failures. Superseded automation runs cannot renew or complete; Agent operations still follow current grants, including the gated Card's read/comment-only rule. Notification delivery remains independent of the gate.

Both run types reuse `deliveries` with `purpose = automation`. The target claims the run under its own authority and receives the authorized input and a renewable run lease. The lease fences run renewal and completion. Card actions use their own resource grants and applicable revision and work fences. Completion records `succeeded` or `failed` for the matching run generation.

Dead-letter delivery, expired claim deadline, expired run lease, Agent-reported failure, and revoked authority fail the current run and emit a `non_blocking` alert through the configured [notification channels](#notification-channels). Failure at firing creates a failed run without waking the Agent. Failure handling and Guard denials on these paths do not change a Card's workflow, open a Blocking Gate, or undo committed Agent actions.

See [northbound admission through settlement](cli/delivery-and-recovery.md#admission-through-settlement) for the delivery sequence. Managed executors follow the same claim and outcome boundaries through their own transport.

## Delivery

Core checks the target Agent's [registered purpose support](07-daemon-and-agent-integrations.md#enrollment-multi-organization-profiles-and-lifecycle) at reservation and claim for both Machine kinds.

- Deduplicate each reservation by its durable source, applicable revision or direct action, and target across all four delivery purposes (`work`, `attention`, `automation`, `notification`). Reserve one live `work` wakeup per Card eligibility generation. Apply the attention coalescing rule before dispatch; freeze each delivery's input once offered. Commit the delivery with its governing decision. Work, attention, and automation runs have finite claim deadlines that survive receipt acknowledgement; the target claims once and obtains a bounded renewable run lease.
- At reservation, freeze the logical Board route: the Card's owning Board, the configured Board anchor when there is no Card, or the Workspace default for unanchored automation. For `local_daemon`, also freeze the first [logical project selection](cli/project-workspaces.md#select-or-generate-a-project) or greenfield mode. At claim, validate the frozen logical route under the governing Workspace and workflow fences, using the [applied binding version](09-http-ws-cli-and-mcp-contracts.md#agent-wakeup-and-claim) for local routes. A managed executor has no local project requirement. If the Board or effective route changes before claim, supersede the old reservation; do not claim it under the new route. Reevaluate eligible work under a fresh reservation and eligibility fence when applicable. For scoped attention or automation, use the existing supersession and source-admission rules; no route change authorizes a second firing or changes the target of an active invocation.
- A delivery pins its target and has a stable ID, attempt generation, and bounded attempt lease. Retry transient failures with bounded backoff; dead-letter permanent or exhausted failures. Gateway `delivered` means socket write only; the Machine acknowledges a durable receipt. On repeated delivery, acknowledge the current attempt without queuing another launch. On restart, resume receipts still pending invocation; recover an ambiguous launch only with an idempotent runtime. Otherwise report the failure without a blind rerun.
- On capacity, drain, or route failure, `not_accepted` reports that no local receipt was held at admission. Under the delivery fence, serialize refusal against receipt acknowledgment, claim, and delegated redemption. A refusal closes only its matching attempt and cannot displace an accepted or claimed attempt; a claim or redemption from a refused or superseded attempt cannot execute. A settled refusal can authorize ordered fallback only for schedule/trigger candidates when no earlier acceptance is unresolved. Direct work uses bounded same-target retry and failure policy.
- An irrecoverable direct `work` delivery or expired claim deadline opens a Blocking Gate only while its reservation is current and unclaimed. Agent-reported work failure or work lease expiry closes the matching claim and can open a gate only for the current claim generation. Superseded failures record audit metadata without pausing newer work. `attention`, `automation`, and `notification` delivery failures follow their own non-blocking failure rules and never open a Blocking Gate.

## Execution status invalidation

Coalesce [execution status changes](09-http-ws-cli-and-mcp-contracts.md#board-agent-and-card-execution-status) through the existing outbox. Send standard Workspace or Board `{scope, seq}` ticks to authorized affected readers; recheck visibility at publish time. Clients refetch the authorized snapshot. Runtime payloads stay off Browser WS, and private local activity and private catalog metadata do not generate these ticks. Expiration is read-only at `fresh_until`; it schedules no wakeup or idle polling.

## Binding invalidations

A change to the Machine binding snapshot (bindings, effective discovery, shared mappings, unmapped policy, Workspace defaults, or execution settings) increments its Organization/Machine version and durably records it in the same transaction. Board or Card project selections stay in Core and do not expose a Machine-wide invalidation. Coalesce pending versions to the highest outstanding version. Existing [due jobs and earlier-only scheduling](10-pwa-ui-operations-and-tech-stack.md#demand-driven-scheduling-and-hibernation) drive bounded retries through an eligible current carrier. A Gateway socket write is not settlement. Clear pending work only through the version acknowledged by the Machine after snapshot application; a late ACK cannot clear a newer version. When no carrier is routable, retain the fact without scheduling a hot retry loop; reschedule on carrier admission. Detach continues to kick the affected Workspace independently.

## Loop Guard

Core counts consecutive Agent-initiated automatic wakeups per Card since the last human action on that Card, across HTTP, CLI, and MCP. The counter covers Card-bound `work`, `attention`, and `automation` wakeups, including work dispatch requested by an Agent. Core uses the authenticated actor of the source action or event, or the firing authorizer of a schedule, to identify Agent initiation. Count each admitted wakeup once; deduplication, retries, candidate fallback for the same run, and coalescing into a pending delivery do not add to the count. A committed human action on the Card—such as a comment, workflow change, Blocking Gate resolution, or explicit resume/reset—clears the pause and resets the count to `0` before any wakeup from that action is evaluated.

Boards inherit Workspace thresholds unless overridden. Workspace and Board administrators can raise, lower, or disable either threshold independently. An unset Board override inherits the Workspace value; explicit `off` disables that threshold, including an existing Hard Stop pause.

| Threshold | Default | Effect                                                                                                                                                   |
| --------- | ------: | -------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Warning   |      15 | On reaching the threshold, send a `non_blocking` notice to visible human assignees and Board or Workspace admins. Agent collaboration continues.         |
| Hard Stop |      30 | On reaching the threshold, notify the same humans and pause subsequent automatic Agent wakeups on that Card until human intervention or explicit resume. |

Configurable, generous Workspace and per-Agent wakeup rate limits and cooldowns bound cross-Card fan-out. A Guard denial suppresses the automatic wakeup and records the reason without changing Card workflow state, opening a Blocking Gate, or rolling back committed updates. Notify humans when a guard stops wakeups; an already reported pause does not generate a new notice for each suppressed wakeup. Loop Guard notices use the human inbox; they do not trigger Proxy Agent wakeups.

Core records `correlation_id` and `causation_id` on events and deliveries where applicable, linking known causes such as source events and runs for audit. The Guard uses authenticated actors and durable Card state, independently of audit linkage.

## Notification channels

Commit the inbox item, unread counts derived from inbox state, and channel delivery intents with the governing decision. Channels do not decide workflow state. Recheck the channel, recipient, and authorized payload on each attempt.

- **Native:** PWA inbox and board badges reflect unread state. Web Push is opt-in and carries a minimal notice; Card details come from the authorized inbox. Bind subscriptions to the human account, remove expired endpoints, and apply checked egress to subscription URLs.
- **Proxy Agent:** A human designates a trusted Agent with its consent and valid Group-to-Machine scheduling access. Send a notification-specific wakeup carrying an opaque alert reference with no Card claim. The Agent redeems the reference once for the delegated alert, then can triage or forward via its own tools. It cannot inherit the recipient's data access or resolve a Blocking Gate. If routing is later revoked or fails, the native inbox remains authoritative.
- **Outbound webhook:** An authorized Workspace administrator or human configures a scoped HTTPS endpoint. Sign timestamp, event ID, and exact body bytes with HMAC-SHA256. Use bounded retries, stable event IDs, DNS and IP checks at connection time, and no redirects. Reject private, loopback, link-local, and deployment-internal destinations. Deliver only allowlisted fields; the endpoint receives neither OwlSpace credentials nor third-party chat credentials.

Next: [Space Files and CLI access](06-space-files-and-cli-access.md).
