# 05. Event bus, wakeup, and Loop Guard

PostgreSQL holds an append-only event log per Workspace. Allocate `seq` under the Workspace authority lock in the governing mutation transaction so a higher committed sequence cannot hide a lower uncommitted event. Events contain IDs, resource revision, actor kind and ID, audit correlation where applicable, and typed payload. Never reuse a sequence. Expiry removes an eligible prefix only.

Replay reads after an opaque principal- and scope-bound cursor in sequence order, under current visibility. Return the scanned-through cursor even when no row was visible. Snapshots and starting cursors share a database snapshot; `cursor_expired` or an authority change requires a fresh authorized snapshot. Browser WS ticks carry view-invalidation hints only; clients recover from missed signals through reconnect, focus, and explicit refresh.

## Direct deterministic dispatch

Subject to [Loop Guard](#loop-guard) admission, the Core reserves one direct `work` delivery for the selected [execution Agent](04-kanban-state-machine-and-handoffs.md#assignment-and-work-ownership) when a Card becomes eligible in `ready`, when it selects an execution Agent while eligible, or on authorized explicit dispatch. An explicit dispatch selects its target, adding the Agent to the assignees if needed under current assignment authority, and records the caller as authorizer. Reservation and claim check the current eligibility generation, dependencies, the recorded authorizer's Card and dispatch grants, and the target's work grants. Claiming the reservation atomically moves `ready -> active` and creates the `work_claim` and `run_fence`.

An eligible Card with no selected execution Agent does not auto-dispatch. The Board prompts for selection; an authorized caller may explicitly dispatch or `@Agent` for attention. The `card.ready_unassigned` event means newly eligible with zero assignees, not merely no execution Agent. If a governing grant is revoked, leave the Card available for explicit reassignment.

## Card attention and steering wakeups

Card attention (`purpose = attention`) brings feedback to an Agent without assigning the Card or creating a work claim. The Board's `assigned_agent_attention` setting controls ambient updates:

- **Explicit `@Agent`** works in both modes on non-archived Cards. A new comment (`card.commented`) or a newly added mention in an edited comment (`card.comment_updated`) creates an immutable delivery per `(source_event_id, target_agent_id)`.
- **`only_mention` (default):** ordinary comments and silent content edits do not wake the execution Agent.
- **`all`:** a new or substantively edited comment or a Card content edit (title, description, or attached artifacts) on `active` or `review` also wakes the execution Agent. Coalesce only undispatched ambient updates per `(workspace_id, card_id, target_agent_id)` to the latest input. When the same event explicitly mentions that Agent, reserve only the explicit delivery. `ready` has no ambient wakeup; its work claim reads current state.

Comment deletion does not directly wake an Agent. Configured [event triggers](#event-triggers) can match comment events, including deletion, independently of the Board setting. Both paths use the [Loop Guard](#loop-guard).

**Admission.** Exclude self-authored events (`actor_principal_id == target_agent_id`). Check the actor's Card visibility and `DispatchAction(machine_id, agent_id)` and the target's Card read access. Recheck both principals' current authority and target eligibility at claim, including the active Board policy and execution Agent for ambient updates and the current comment for explicit mentions. A removed mention or deleted comment cannot admit a pending mention claim. Read the current authorized comment when assembling the input.

**Outcome.** The target Agent claims a bounded attention lease and receives the authorized triggering input. An attention turn may no-op, comment, attach artifacts, or take an authorized revision-fenced action under the [normal workflow rules](04-kanban-state-machine-and-handoffs.md), including a fresh work claim. When the target has a current work claim on the Card, the adapter coordinates the update through [live steer or interrupt-and-resume](07-daemon-and-agent-integrations.md#card-thread-binding-and-active-updates). Attention failure records a `non_blocking` notice to the triggering human or authorized Workspace admins without changing workflow state. The [Loop Guard](#loop-guard) governs admission denials. An unauthorized mention remains informational.

```mermaid
flowchart TD
    Ready["Eligible ready Card with execution Agent"] --> WorkGuard{"Loop Guard"}
    WorkGuard -->|"admitted"| Work["Reserve work"]
    WorkGuard -->|"denied"| WorkNotice["Keep ready; notify humans"]
    Work -->|"claim ready to active"| Active["Active work claim"]
    Active -->|"submit"| Review["Review"]
    Active -->|"finish"| Done["Done"]
    Done -->|"unblocks downstream"| Ready
    Active -->|"open gate"| Blocked["Blocked / gate open"]
    Blocked -->|"resolved to ready"| Ready

    Change["Card feedback"] --> Policy{"Attention input?"}
    Review -->|"feedback"| Change
    Policy -->|"explicit @ in either mode"| Authorize{"Authorized target and actor?"}
    Policy -->|"all: active or review comment/content edit"| Authorize
    Policy -->|"only_mention without @; deletion; other update"| Silent["No direct attention"]
    Authorize -->|"no"| Silent
    Authorize -->|"yes"| Guard{"Loop Guard"}
    Guard -->|"denied"| Notice["Non-blocking notice"]
    Guard -->|"admitted"| Claim["Claim attention"]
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

## Channel and DM attention

Channel messages never enter Workspace event replay, fire `event_triggers`, or generate outbound webhooks. Commit message mutations, eligible attention reservations, and notification intents together. After commit, publish only [scoped Browser invalidations](09-http-ws-cli-and-mcp-contracts.md#channels-messages-and-card-links).

- **Public and private Channels:** A message in the current thread epoch with an explicit `@Agent`, or an edit that adds one, can reserve `attention` for that target. Exclude self-mentions and deduplicate by message mutation and target. At claim, recheck the current mention, the actor's read and dispatch authority, and the target's read authority, including private Channel membership. A mention without dispatch authority remains informational. Supply the authorized triggering message or edit even when it predates the Agent's last history position. Include bounded authorized discussion since that position, including messages without mentions. The claim identifies any omitted range for on-demand history reads. Encourage Agents to fetch more context when needed and promote substantial work to Cards.
- **DMs:** Each new human message implicitly requests `attention` from the bound target under [DM authority](03-identity-permissions-and-privacy.md#channel-and-dm-authority). Edits do not create a separate DM wakeup. Coalesce consecutive undispatched messages for that pair. A claim captures all new human messages in the current epoch since the last successful claim, in Channel order, and advances the per-target claim cursor atomically with the lease. The claimed range stays fixed for reconciliation. Settle any redundant offer whose messages were already claimed, without starting a turn. Agent replies never wake themselves.

Channel attention takes a bounded attention lease without acquiring a `work_claim` or `run_fence`. A context reset fences new claims and first input for the previous `thread_epoch`. Core assembles automatic input only from messages after the current divider. When [executor admission](07-daemon-and-agent-integrations.md#channel-and-dm-turns) defers input behind an active turn, park it without an open offer for that Channel and Agent. The active lease's settlement or expiry makes deferred input eligible for a new offer and claim deadline. While parked, no claim deadline or periodic offer retry is active. Recheck authority before delivering claimed input. Record failure as non-blocking under current Channel visibility; DM notices go only to the owner account. A terminal failure does not rewrite message history or move a Card.

Explicit `@human` mentions newly introduced by a public or private Channel message or edit, and Agent replies in DMs, generate [Inbox and optional Web Push](#notification-channels) intents for the authorized human recipient. Recheck visibility before publication; DM pushes contain no message body or participant details.

## Schedules and event triggers

Humans and Agents co-manage Boards, Cards, schedules, and event triggers through the PWA, CLI, or MCP under standard [`AutomationWrite` RBAC authority](03-identity-permissions-and-privacy.md#automation-authority), access to the target scope and any anchor, and a Group-to-Machine dispatch grant for each configured candidate Agent in `target_agent_ids` (subject to existing Workspace and owner authority ceilings). Core enforces quota caps and commits an immutable audit and change-log entry (actor, principal kind, configuration revision, and changed fields) for every create, edit, enable, or disable mutation without requiring human approval.

Both Machine kinds use the same admission rules. The Core evaluates time and event predicates; the target Agent interprets prompts and makes workflow decisions through authorized actions.

### Scheduled triggers

`schedules` store `once`, `cron`, or `interval` timing, an IANA time zone, an ordered list of candidate target Agents (`target_agent_ids`, 1 or more targets in priority order), a `prompt`, an optional `board_id` or `card_id` anchor, and the durable UTC deadline `next_run_at` (`TIMESTAMPTZ`). A `once` schedule has one occurrence; a `cron` schedule evaluates in its configured zone; an `interval` schedule uses elapsed time. Due processing deduplicates each occurrence into a `schedule_run` and advances or clears `next_run_at` in the same transaction as the firing decision. A committed earlier deadline wakes the [scheduler](10-pwa-ui-operations-and-tech-stack.md#demand-driven-scheduling-and-hibernation).

On a claim, the selected target Agent receives the prompt and authorized context. It can inspect boards, cards, schedules, and run histories, create or split Cards, update authorized Card content (recording a change entry in [`card_activity`](04-kanban-state-machine-and-handoffs.md#handoffs-comments-and-artifacts)), assign and wake work Agents, notify humans, or report `succeeded` without touching a Card.

- Overlap defaults to `skip`: if the schedule already has an active run (including one awaiting delivery or claim), advance the schedule without queuing another run.
- Misfire defaults to `coalesce`: collapse missed occurrences into one firing and advance to the next future deadline. Apply the overlap rule to that firing as well.
- A configurable consecutive-failure limit pauses a recurring schedule and notifies its human administrators or owners. A successful run resets the count; skipped, coalesced, or `skipped_no_available_target` occurrences do not count as failures.
- Enforce the configured maximum active schedules and minimum recurring interval, supplied by `QuotaPolicy` in wrappers.

### Event triggers

`event_triggers` subscribe to Workspace or Board Kanban events such as `card.created`, `card.moved` (optionally filtered by entry into a particular Column), `card.commented`, `card.comment_updated`, `card.comment_deleted`, `card.ready_unassigned` for newly eligible unassigned work, and `card.prerequisite_reopened` when an upstream `done -> backlog` or `cancelled -> backlog` transition affects an `active` or `review` downstream Card. Each trigger holds Markdown `instructions`, filters, and an ordered list of candidate target Agents (`target_agent_ids`, 1 or more targets in priority order). Record matching `trigger_runs` durably with the source event using event metadata; deduplicate by source event, trigger revision, and trigger ID. Exclude events authored by any of the trigger's configured candidate Agents (`actor_principal_id IN target_agent_ids`). Replay by clients does not fire triggers. The selected target receives authorized event context (with cross-Board prerequisite details filtered under current visibility) and uses the same CLI or MCP actions as other Agents to inspect, steer/comment, split, assign, or otherwise coordinate work.

Enforce `max_active_event_triggers` per Workspace in the transaction that creates or enables an active trigger. Self-host sets the cap in local configuration; wrappers supply it through `QuotaPolicy`.

### Automation runs and failures

The principal authorizing the active configuration revision is the firing authorizer. Record the authorizer, configuration revision, causal input, and selected Agent on the run. At firing time walk `target_agent_ids` in order and select the first Agent whose Machine is currently available. A Machine using Gateway WS must have a routable Workspace carrier; a wrapper-owned Machine uses its managed executor's current availability result instead. Obtain any external availability result outside the Workspace lock, then fence the configuration and commit the selection and delivery together. If no candidate is available at firing time, record `skipped_no_available_target` without a wakeup, failure increment, or Blocking Gate.

Candidate order only compensates for Machines unavailable at firing time. Recheck the authorizer's grants, the selected Agent's grants and `automation` purpose, and the usual dispatch and Loop Guard rules at admission and claim. A policy denial is not an offline fallback. Dispatch once to the selected Agent; any delivery retry addresses the same Agent and delivery ID. A refusal, lost connection, timeout, or execution failure after selection never switches targets. Configuration changes fence unclaimed runs from superseded revisions.

The `blocked` category pauses automatic `work` dispatch on the Card. Scheduled and event-trigger `automation` and explicit mentions use their normal admission rules, so authorized Agents can receive context and help resolve a blocker. Automation and attention leases grant no Card work claim; acquiring one still follows the normal workflow rules. Changing the Card category does not cancel a current automation or attention lease.

Both run types reuse `deliveries` with `purpose = automation`. The target claims the run under its own authority and receives the authorized input and a renewable run lease. The lease fences run renewal and completion. Card actions use their own resource grants and applicable revision and work fences. Completion records `succeeded` or `failed` for the matching run generation.

Dead-letter delivery, expired claim deadline, expired run lease, Agent-reported failure, and revoked authority fail the current run and emit a `non_blocking` alert through the configured [notification channels](#notification-channels). Failure at firing creates a failed run without waking the Agent. Failure handling and Guard denials on these paths do not change a Card's workflow, open a Blocking Gate, or undo committed Agent actions.

See [northbound admission through settlement](cli/delivery-and-recovery.md#admission-through-settlement) for the delivery sequence. Managed executors follow the same claim and outcome boundaries through their own transport.

## Delivery

Core checks the target Agent's [registered purpose support](07-daemon-and-agent-integrations.md#enrollment-multi-organization-profiles-and-lifecycle) at reservation and claim for both Machine kinds.

- Deduplicate each reservation by its durable source, applicable revision or direct action, and target across all three delivery purposes (`work`, `attention`, `automation`). Reserve one live `work` wakeup per Card eligibility generation. Apply the attention coalescing rules before dispatch. Freeze each delivery's input once offered. For Channel attention, freeze the offer and its sources at that point and fix the incremental history range on successful claim. Commit the delivery with its governing decision. Work, attention, and automation runs have finite claim deadlines that survive receipt acknowledgement; the target claims once and obtains a bounded renewable run lease.
- At reservation, freeze the logical anchor route: the Card's owning Board, the attention Channel (including DMs), the configured automation Board when there is no Card, or the Workspace default for unanchored automation. For `local_daemon`, also freeze the first [logical project selection](cli/project-workspaces.md#select-or-generate-a-project) or greenfield mode. At claim, validate the frozen logical route under the governing Workspace and workflow fences, using the [applied binding version](09-http-ws-cli-and-mcp-contracts.md#agent-wakeup-and-claim) for local routes. A managed executor has no local project requirement. If the logical anchor route or effective project changes before claim, supersede the old reservation; do not claim it under the new route. Reevaluate eligible work under a fresh reservation and eligibility fence when applicable. For scoped attention or automation, use the existing supersession and source-admission rules; no route change authorizes a second firing or changes the target of an active invocation.
- A delivery pins its target and has a stable ID, attempt generation, and bounded attempt lease. Retry transient failures with bounded backoff; dead-letter permanent or exhausted failures. Gateway `delivered` means socket write only; the Machine acknowledges a durable receipt. On repeated delivery, acknowledge the current attempt without queuing another launch. On restart, resume receipts still pending invocation; recover an ambiguous launch only with an idempotent runtime. Otherwise report the failure without a blind rerun.
- On capacity, drain, or route failure, `not_accepted` reports that no local receipt was held at admission. Under the delivery fence, serialize refusal against receipt acknowledgment and claim. A refusal closes only its matching attempt and cannot displace an accepted or claimed attempt; a claim from a refused or superseded attempt cannot execute. Any retry uses the same selected target.
- An irrecoverable direct `work` delivery or expired claim deadline opens a Blocking Gate only while its reservation is current and unclaimed. Agent-reported work failure or work lease expiry closes the matching claim and can open a gate only for the current claim generation. Superseded failures record audit metadata without pausing newer work. `attention` and `automation` delivery failures follow their own non-blocking failure rules and never open a Blocking Gate.

## Execution status invalidation

Coalesce [execution status changes](09-http-ws-cli-and-mcp-contracts.md#board-agent-and-card-execution-status) through the existing outbox. Send standard Workspace or Board `{scope, seq}` ticks to authorized affected readers; recheck visibility at publish time. Clients refetch the authorized snapshot. Runtime payloads stay off Browser WS, and local diagnostics do not generate these ticks. Status projection schedules no background wakeup or idle polling.

## Binding invalidations

A change to the Machine binding snapshot (bindings, authorized project mappings, or Workspace defaults) increments `binding_version` on `machines` and sets its retry deadline in the same transaction. Pending invalidations live directly on `machines` (`binding_version > acked_binding_version`), naturally coalescing to the highest outstanding version. Board, Card, or Channel project selections stay in Core and do not expose a Machine-wide invalidation. Existing [due jobs and earlier-only scheduling](10-pwa-ui-operations-and-tech-stack.md#demand-driven-scheduling-and-hibernation) drive bounded retries through an eligible current carrier. A Gateway socket write is not settlement. Clear pending work only by advancing `acked_binding_version` after the Machine acknowledges snapshot application; a late ACK cannot clear a newer version. When no carrier is routable, retain `binding_version > acked_binding_version` without scheduling a hot retry loop; reschedule on carrier admission. Detach continues to kick the affected Workspace independently.

## Loop Guard

Core counts consecutive Agent-initiated automatic wakeups per Card since the last human action on that Card, across HTTP, CLI, and MCP. The counter covers Card-bound `work`, `attention`, and `automation` wakeups, including work dispatch requested by an Agent. Core uses the authenticated actor of the source action or event, or the firing authorizer of a schedule, to identify Agent initiation. Count each admitted wakeup once; deduplication, same-target retries, and coalescing into a pending delivery do not add to the count. An authorized Agent can resolve a Blocking Gate; count any resulting automatic Agent wakeup under the same rules without resetting the counter. A committed human Card action, including gate resolution, clears the pause and resets the count to `0` before evaluating any wakeup.

Core also counts consecutive Agent-initiated attention wakeups per public or private Channel across all Agent targets, using the same admission and deduplication rules. A committed human message clears the pause and resets the Channel count before evaluating its wakeups. Authorized explicit resume resets the applicable anchor; DM replies do not initiate automatic wakeups and DMs do not accrue consecutive wakeups.

Resolve Warning and Hard Stop independently, from system defaults through Organization and Workspace to the Board (for Cards) or non-DM Channel. The most specific non-`inherit` setting wins. Authorized administrators set each threshold to `inherit`, a positive integer, or `off`. Effective Hard Stop `off` disables the pause, including one already in effect.

| Threshold | Default | Effect                                                                                                           |
| --------- | ------: | ---------------------------------------------------------------------------------------------------------------- |
| Warning   |      15 | On reaching the threshold, send a `non_blocking` notice to authorized recipients. Agent collaboration continues. |
| Hard Stop |      30 | On reaching the threshold, notify the same humans and pause subsequent automatic Agent wakeups on that anchor.   |

Guard notices go to visible Card assignees and Board or Workspace admins for Card anchors, and to authorized Channel managers for Channel anchors. Workspace and per-Agent wakeup rate limits and cooldowns bound fan-out across anchors. A Guard denial suppresses the automatic wakeup and records the reason without changing Card workflow state, opening a Blocking Gate, or rolling back committed updates. Notify humans when a guard stops wakeups; an already reported pause does not generate a new notice for each suppressed wakeup. Loop Guard notices use the configured human [notification channels](#notification-channels).

Core records `correlation_id` and `causation_id` on events and deliveries where applicable, linking known causes such as source events and runs for audit. The Guard uses authenticated actors and durable state for the Card or Channel anchor, independently of audit linkage.

## Notification channels

Commit inbox items and eligible channel intents with the governing decision. The PWA inbox and unread badges are native notifications; opt-in Web Push signals the inbox, with only a minimal notice in the push payload. Bind push subscriptions to an account, remove expired endpoints, and apply the [shared outbound URL policy](09-http-ws-cli-and-mcp-contracts.md#outbound-url-policy). Notifications do not decide workflow state.

### Outbound webhooks

Outbound webhooks are the only external notification integration. Organization owners and admins can configure multiple distinct Organization defaults. An eligible Workspace inherits those defaults unless inheritance is disabled, and its admins can add multiple Workspace webhooks. A webhook belongs to exactly one scope and has its own ID, HTTPS URL, signing secret, enabled state, and explicit subscribed event-type list. Core delivers a Workspace event once per matching enabled webhook across applicable scopes. A matching URL on two webhook registrations does not merge them. Recheck the webhook's scope, current configuration, and event eligibility on every attempt.

The subscription selector lists only supported event types, each with a declared, allowlisted `data` schema. For example, `card.moved` carries `{card_id, board_id, revision, from_category, to_category}` and `card.commented` carries `{card_id, board_id, comment_id, revision}` without comment text. Each payload contains `event_id`, `event_type`, `occurred_at` (UTC RFC 3339), `organization_id`, `workspace_id`, and `data`. Commit delivery intents with the source event. Do not include credentials, private runtime details, or fields outside the reviewed event shape.

Send JSON over HTTPS under the [shared outbound URL policy](09-http-ws-cli-and-mcp-contracts.md#outbound-url-policy). Use `X-OwlSpace-Event-Id` and `X-OwlSpace-Timestamp` (Unix seconds), plus `X-OwlSpace-Signature: v1=<hex HMAC-SHA256>` computed with the webhook's secret over `{timestamp}.{event_id}.{raw_body}`. Sign the exact serialized bytes; reuse the event ID and body on retry and sign a fresh timestamp for each attempt. Receivers verify the signature and timestamp (within five minutes) and deduplicate by event ID for that subscription.

A `2xx` settles delivery. Retry transport failures, `408`, `429`, and `5xx` with bounded backoff, at most five attempts including the initial delivery. Other responses, including redirects, settle as failed. Keep per-webhook delivery history so administrators can identify failures without exposing the secret.

Next: [Space Files and CLI access](06-space-files-and-cli-access.md).
