# 05. Event bus, wakeup, and Loop Guard

PostgreSQL holds an append-only event log per Workspace. Allocate `seq` under the Workspace authority lock in the governing mutation transaction so a higher committed sequence cannot hide a lower uncommitted event. Events contain IDs, resource revision, actor kind and ID, audit correlation where applicable, and typed payload. Never reuse a sequence. Expiry removes an eligible prefix only.

Replay reads after an opaque principal- and scope-bound cursor in sequence order, under current visibility. Return the scanned-through cursor even when no row was visible. Snapshots and starting cursors share a database snapshot; `cursor_expired` or an authority change requires a fresh authorized snapshot. Browser WS ticks carry view-invalidation hints only; clients recover from missed signals through reconnect, focus, and explicit refresh.

## Card organization replay

Card metadata changes append one `card.updated` event with the Card revision. Reparenting includes `parent_card_id: {from, to}` so clients can invalidate both parents' projections across Boards. Child creation, movement, and archival supply the parent ID when applicable. Priority, hierarchy, Milestone, and Label changes alone do not affect eligibility or ambient Card attention.

Milestone and Label changes publish Workspace-anchored invalidations (`resource_kind = workspace`, `resource_id = workspace_id`) with `{kind, id, revision}`. Consumers refetch definitions under current Workspace read authority. Auto-archive emits `card.archived` with `actor_kind = system` and a null `actor_id`; `system` is an internal actor.

## Direct deterministic dispatch

Subject to [Loop Guard](#loop-guard) admission, the Core reserves one direct `work` delivery for the selected [execution Agent](04-kanban-state-machine-and-handoffs.md#assignment-and-work-ownership) when a Card becomes eligible in `ready`, when it selects an execution Agent while eligible, or on authorized explicit dispatch. An explicit dispatch selects its target, adding the Agent to the assignees if needed under current assignment authority, and records the caller as authorizer. Reservation and claim check the current eligibility generation, dependencies, the recorded authorizer's Card and dispatch grants, and the target's work grants. Claiming the reservation atomically moves `ready -> active` and creates the `work_claim` and `run_fence`.

An eligible Card with no selected execution Agent does not auto-dispatch. The Board prompts for selection; an authorized caller may explicitly dispatch or `@Agent` for attention. The `card.ready_unassigned` event means newly eligible with zero assignees, not merely no execution Agent. If a governing grant is revoked, leave the Card available for explicit reassignment.

## Card attention and steering wakeups

Card attention (`purpose = attention`) brings feedback to an Agent without assigning the Card or creating a work claim. The Board's `assigned_agent_attention` setting controls ambient updates:

- **Explicit `@Agent`** works in both modes on non-archived Cards. A new comment (`card.commented`) or a newly added mention in an edited comment (`card.comment_updated`) creates an immutable delivery per `(source_event_id, target_agent_id)`.
- **`only_mention` (default):** ordinary comments and silent content edits do not wake the execution Agent.
- **`all`:** a new or substantively edited comment or a Card content edit (title, description, or attached artifacts) on `active` or `review` also wakes the execution Agent. Coalesce only undispatched ambient updates per `(workspace_id, card_id, target_agent_id)` to the latest input. When the same event explicitly mentions that Agent, reserve only the explicit delivery. `ready` has no ambient wakeup; its work claim reads current state. An edit that removes an Agent detaches its unclaimed explicit comment intent in the same transaction. A continuous mention preserves its intent; adding a removed target again creates a new one. Claim and retry recheck source detachment.

Comment deletion does not directly wake an Agent. Configured [event triggers](#event-triggers) can match comment events, including deletion, independently of the Board setting. Both paths use the [Loop Guard](#loop-guard).

**Admission.** Exclude self-authored events (`actor_principal_id == target_agent_id`). Check the actor's Card visibility and `DispatchAction(machine_id, agent_id)` and the target's Card read access. Recheck both principals' current authority and target eligibility at claim, including the active Board policy and execution Agent for ambient updates and the current comment for explicit mentions. A removed mention or deleted comment cannot admit a pending mention claim. Read the current authorized comment when assembling the input.

**Outcome.** The target Agent claims a bounded attention lease and receives the authorized triggering input. An attention turn may no-op, comment, attach artifacts, or take an authorized revision-fenced action under the [normal workflow rules](04-kanban-state-machine-and-handoffs.md), including a fresh work claim. When the target has a current work claim on the Card, the adapter coordinates the update through [live steer or interrupt-and-resume](07-daemon-and-agent-integrations.md#card-thread-binding-and-active-updates). Attention failure records a `system` notice to the triggering human or authorized Workspace admins under current Card visibility. The [Loop Guard](#loop-guard) governs admission denials. An unauthorized mention remains informational.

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

Channel messages never enter Workspace event replay, fire `event_triggers`, or generate outbound webhooks. Commit message mutations, eligible attention reservations, and Inbox notices together. After commit, publish only [scoped Browser invalidations](09-http-ws-cli-and-mcp-contracts.md#channels-messages-and-card-links).

**Public and private Channels.** Each new message can reserve one `attention` delivery per distinct target:

- Explicit `@Agent` mentions address those Agents, excluding the sender. A human reply also addresses the original Agent author, even when it mentions another Agent. Agent replies alone never wake another Agent.
- A new human post without a reply or any structured mention addresses the current default response Agent, if configured. Browser viewers cannot trigger Agent attention. A direct reply to a human or a human mention suppresses the default even when it produces no delivery.
- Each Channel message retains its own trigger. Deliver its authorized reference even when the message predates the Agent's last history position, together with bounded discussion since that position. The claim identifies omitted history for on-demand reads.

An edit can reserve attention only for newly addressed explicit Agents. Body-only edits and continuous targeting preserve the original request. Removing a target and adding it back creates a fresh intent. Changing the default never transfers old posts to its replacement or revives them on reselection. At claim and retry, recheck the current source, epoch, authorizing caller's read and dispatch authority, and target read authority, including private membership. Implicit default delivery also requires current response eligibility. Detaching a source fences unclaimed work and retries; an existing claim retains its normal settlement contract.

**Agent DMs.** Each new human message implicitly requests `attention` from the bound target under [DM authority](03-identity-permissions-and-privacy.md#channel-and-dm-authority). Edits do not create a separate DM wakeup. Coalesce consecutive undispatched messages for that pair, including into a parked continuation or one made pending by its blocker's settlement. A claim captures all new human messages in the current epoch since the last successful claim, in Channel order, and advances the per-target claim cursor atomically with the lease. The claimed range stays fixed for reconciliation. Settle any redundant offer whose messages were already claimed, without starting a turn. Agent replies never wake themselves.

Channel attention takes a bounded attention lease without acquiring a `work_claim` or `run_fence`. A context reset fences new claims and first input for the previous `thread_epoch`. Core assembles automatic input only from messages after the current divider. When [executor admission](07-daemon-and-agent-integrations.md#channel-and-dm-turns) defers input behind an active turn, park it without an open offer for that Channel and Agent. The active lease's settlement or expiry makes deferred input eligible for a new offer and claim deadline. While parked, no claim deadline or periodic offer retry is active. Recheck authority before delivering claimed input. Record attention failure as a `system` notice to the triggering human or authorized Workspace admins under current Channel visibility; DM notices go only to the owner account. A terminal failure does not rewrite message history or move a Card.

A new reply to another human, a newly introduced `@human` mention (including on edit), or an Agent DM message including first contact creates a [`mention` notice](#native-inbox) for each authorized recipient. A reply and mention of the same recipient in one post produce one notice. Ordinary public Channel messages only update the sidebar's unread dot.

### Human retry

An authorized human can retry a failed turn in a readable public or private Channel or Agent DM. A retry is a new attention reservation with its own offer, claim, and settlement. If the parent ever claimed a range, the new reservation inherits it; an unclaimed retry also passes its inherited range on to its child. A pre-claim failure with no prior range uses the normal first-claim cursor. A fixed range excludes newly appended input and is read against current visibility; advancing the cursor never rewinds it. Ordinary pending DM input coalesces independently of retries.

The target must still accept attention and retain current Channel read authority. Core rechecks the triggering Channel intent or surviving human DM input, freezes the current route, and applies Workspace and Agent reservation limits. Only accepted retries reset the Loop Guard for public and private Channels. See [Channel delivery retry](09-http-ws-cli-and-mcp-contracts.md#channel-delivery-retry) for the endpoint and failure eligibility.

## Schedules and event triggers

Humans and Agents co-manage Boards, Cards, schedules, and event triggers through the PWA, CLI, or MCP under standard [`AutomationWrite` RBAC authority](03-identity-permissions-and-privacy.md#automation-authority), access to the target scope and any anchor, and a Group-to-Machine dispatch grant for each configured candidate Agent in `target_agent_ids` (subject to existing Workspace and owner authority ceilings). Core enforces quota caps and commits an immutable audit and change-log entry (actor, principal kind, configuration revision, and changed fields) for every create, edit, enable, or disable mutation without requiring human approval.

Both Machine kinds use the same admission rules. The Core evaluates time and event predicates; the target Agent interprets prompts and makes workflow decisions through authorized actions.

### Scheduled triggers

`schedules` store `once`, `cron`, or `interval` timing, an IANA time zone, an ordered list of candidate target Agents (`target_agent_ids`, 1 or more targets in priority order), a `prompt`, an optional `board_id` or `card_id` anchor, and the durable UTC deadline `next_run_at` (`TIMESTAMPTZ`). A `once` schedule has one occurrence; a `cron` schedule evaluates in its configured zone; an `interval` schedule uses elapsed time. Due processing deduplicates each occurrence into a `schedule_run` and advances or clears `next_run_at` in the same transaction as the firing decision. A managed availability timeout parks the due occurrence for 15 seconds. Organization write suspension parks it for ten minutes without advancing the occurrence or counting a failure. The original occurrence slot stays in `next_run_at`; the scheduler uses the durable retry deadline until the attempt can proceed. A committed earlier deadline wakes the [scheduler](10-pwa-ui-operations-and-tech-stack.md#demand-driven-scheduling-and-hibernation).

On a claim, the selected target Agent receives the prompt and authorized context. It can inspect boards, cards, schedules, and run histories, create or split Cards, update authorized Card content (recording a change entry in [`card_activity`](04-kanban-state-machine-and-handoffs.md#handoffs-comments-and-artifacts)), assign and wake work Agents, [notify humans](#explicit-agent-notify), or report `succeeded` without touching a Card.

- Overlap defaults to `skip`: if the schedule already has an active run (including one awaiting delivery or claim), advance the schedule without queuing another run.
- Misfire defaults to `coalesce`: collapse missed occurrences into one firing and advance to the next future deadline. Apply the overlap rule to that firing as well.
- A configurable consecutive-failure limit pauses a recurring schedule and creates a `system` notice for its human administrators or owners. A successful run resets the count; skipped, coalesced, or `skipped_no_available_target` occurrences do not count as failures.
- Enforce the configured maximum active schedules and minimum recurring interval, supplied by `QuotaPolicy` in wrappers. After a firing, advance a recurring schedule to the first real slot strictly after the due pass and at least the current minimum interval after the resolved slot.

Archiving a schedule’s anchor pauses the configuration and clears its firing deadline. Retiring a Column pauses event triggers bound to it and supersedes their unclaimed runs.

On write restoration, the Organization policy transaction can call `automation::resume_write_suspended` to make still-parked active schedules and pending-selection trigger runs due for that Organization. Publish `record_committed_wake(now)` after commit. The original schedule slot or trigger event remains the basis for deduplication.

### Event triggers

`event_triggers` subscribe to Workspace or Board Kanban events such as `card.created`, `card.moved` (optionally filtered by entry into a particular Column), `card.commented`, `card.comment_updated`, `card.comment_deleted`, `card.ready_unassigned` for newly eligible unassigned work, and `card.prerequisite_reopened` when an upstream `done -> backlog` or `cancelled -> backlog` transition affects an `active` or `review` downstream Card. Each trigger holds Markdown `instructions`, filters, and an ordered list of candidate target Agents (`target_agent_ids`, 1 or more targets in priority order). Record matching `trigger_runs` durably with the source event using event metadata; deduplicate by source event, trigger revision, and trigger ID. Exclude events authored by any of the trigger's configured candidate Agents (`actor_principal_id IN target_agent_ids`). Replay by clients does not fire triggers. The selected target receives authorized event context (with cross-Board prerequisite details filtered under current visibility) and uses the same CLI or MCP actions as other Agents to inspect, steer/comment, split, assign, or otherwise coordinate work.

Organization write suspension parks pending target selection for ten minutes without discarding the source event or superseding the run. Enforce `max_active_event_triggers` per Workspace in the transaction that creates or enables an active trigger. Self-host sets the cap in local configuration; wrappers supply it through `QuotaPolicy`.

### Automation runs and failures

The principal authorizing the active configuration revision is the firing authorizer. Record the authorizer, configuration revision, causal input, and selected Agent on the run. At firing time walk `target_agent_ids` in order and select the first Agent whose Machine is currently available. A Machine using Gateway WS must have a routable Workspace carrier; a wrapper-owned Machine uses its managed executor's current availability result instead. Obtain any external availability result outside the Workspace lock, then fence the configuration and commit the selection and delivery together. If no candidate is available at firing time, record `skipped_no_available_target` without a wakeup, failure increment, or Blocking Gate.

Candidate order only compensates for Machines unavailable at firing time. Recheck the authorizer's grants, the selected Agent's grants and `automation` purpose, and the usual dispatch and Loop Guard rules at admission and claim. A policy denial is not an offline fallback. Dispatch once to the selected Agent; any delivery retry addresses the same Agent and delivery ID. A refusal, lost connection, timeout, or execution failure after selection never switches targets. A paused or deleted configuration, or a revision mismatch, supersedes its unclaimed delivery and run. A once schedule completes its configuration when it fires; its pending run remains claimable. A held lease retains its snapshotted prompt or instructions after an edit or pause.

The `blocked` category pauses automatic `work` dispatch on the Card. Scheduled and event-trigger `automation` and explicit mentions use their normal admission rules, so authorized Agents can receive context and help resolve a blocker. Automation and attention leases grant no Card work claim; acquiring one still follows the normal workflow rules. Card category changes and cross-Board moves preserve automation reservations when the effective route stays valid. Card or Board archival supersedes unclaimed automation runs anchored to that Card or its current Board. The delivery keeps its selected Agent and the input projects any currently visible Card context from its owning Board.

Both run types reuse `deliveries` with `purpose = automation`. The target claims the run under its own authority and receives the authorized input and a renewable run lease. The lease fences run renewal and completion. Card actions use their own resource grants and applicable revision and work fences. Completion records `succeeded` or `failed` for the matching run generation.

Dead-letter delivery, expired claim deadlines or leases, and Agent-reported failures fail the run and emit a [`system` alert](#native-inbox) to the visible human run authorizer, falling back to visible Workspace and Organization administrators. Route and authority revocation supersede the affected delivery and run. Recurring schedules count failures and reset on success only for the run’s configuration revision. Reaching the configured limit pauses the schedule, records an actorless audit with `cause_run_id`, and emits a `schedule_paused` system notice. Failure at firing creates a failed run without waking the Agent. Failure handling and Guard denials on these paths do not change a Card's workflow, open a Blocking Gate, or undo committed Agent actions.

See [northbound admission through settlement](cli/delivery-and-recovery.md#admission-through-settlement) for the delivery sequence. Managed executors follow the same claim and outcome boundaries through their own transport.

## Delivery

Core checks the target Agent's [registered purpose support](07-daemon-and-agent-integrations.md#enrollment-multi-organization-profiles-and-lifecycle) at reservation and claim for both Machine kinds.

- Deduplicate each reservation by its durable source, applicable revision or direct action, and target across all three delivery purposes (`work`, `attention`, `automation`). Reserve one live `work` wakeup per Card eligibility generation. Apply the attention coalescing rules before dispatch. Freeze each delivery's input once offered. For Channel attention, freeze the offer and its sources at that point and fix the incremental history range on successful claim. Commit the delivery with its governing decision. Work, attention, and automation runs have finite claim deadlines that survive receipt acknowledgement; the target claims once and obtains a bounded renewable run lease.
- At reservation, freeze the logical anchor route: the Card's owning Board, the attention Channel (including DMs), the configured automation Board when there is no Card, or the Workspace default for unanchored automation. For `local_daemon`, also freeze the first [logical project selection](cli/project-workspaces.md#select-or-generate-a-project) or greenfield mode. At claim, validate the frozen logical route under the governing Workspace and workflow fences, using the [applied binding version](09-http-ws-cli-and-mcp-contracts.md#agent-wakeup-and-claim) for local routes. A managed executor has no local project requirement. If the logical anchor route or effective project changes before claim, supersede the old reservation; do not claim it under the new route. Reevaluate eligible work under a fresh reservation and eligibility fence when applicable. An `active` to `active` cross-Board move preserves a claimed Work run and its frozen project. Renewal, fenced writes, completion, and lease recovery use the Card's current owning Board and the exact Work Claim, generation, and Agent. For scoped attention or automation, the existing source and supersession rules apply.
- A delivery pins its target and has a stable ID, attempt generation, and bounded attempt lease. Retry transient failures with bounded backoff; dead-letter permanent or exhausted failures. Either Gateway sends a targeted `wakeup` to the current Machine carrier; `delivered` confirms only a socket write. The Machine sends `receipt` over that carrier after accepting the offer. See [Machine WebSocket](09-http-ws-cli-and-mcp-contracts.md#machine-websocket) for frames and fences. On repeated delivery, acknowledge the current attempt without queuing another launch. On restart, resume receipts still pending invocation; recover an ambiguous launch only with an idempotent runtime. Otherwise report the failure without a blind rerun.
- On capacity, drain, or route failure, `not_accepted` reports that no local receipt was held at admission. Under the delivery fence, serialize refusal against receipt acknowledgment and claim. A refusal closes only its matching attempt and cannot displace an accepted or claimed attempt; calling `not_accepted` on an already `receipted` attempt returns `AlreadyAccepted` without changing state. A claim from a refused or superseded attempt cannot execute. Any retry uses the same selected target. Eligible Channel input refused as `deferred` waits for the referenced attention claim to settle or expire.
- A confirmed incompatible admission terminates through the normal failure effects with safe reason `executor_refused`. Core allows one short retry for an unconfirmed local incompatible refusal from a legacy daemon. Capacity and drain refusals retry after 5, 15, 30, 60, or 120 seconds with small positive jitter, capped at the existing `claim_by`. A newly routable carrier can expedite the retry; unparking resets the refusal count. Deferred admission keeps its exact blocker claim fence.
- Transport retries and receipts leave the durable status outbox unchanged unless the visible projection changes. A receipt keeps its claim deadline; an ordinary retry contributes its next retry/claim deadline. A newly visible phase, terminal transition, or managed intake can request immediate work.
- A managed executor may settle an `automation` or `attention` delivery with a typed `business_skip` outcome and a safe reason code (distinct from transport refusal and execution failure), either **pre-claim** on an actual `offered` attempt fenced by `AttemptFence` (`delivery_id`, `attempt_generation`) or **post-claim** fenced by `ClaimFence` (`claim_generation`). Presence availability checks remain strictly read-only and never terminate a delivery or emit an Inbox notice; transient transport failures and timeouts retain ordinary retry semantics. For `automation`, `business_skip` closes the run without tripping the recurring schedule failure circuit breaker. For `attention` on a Card, Channel, or Agent DM, `business_skip` closes the delivery once without leaving an open lease and emits a `system` Inbox notice under the standard attention visibility rule (to the triggering human or authorized Workspace admins on Cards and Channels, and exclusively to the DM human owner for Agent DMs). Neither `business_skip` nor delivery failure on `attention` or `automation` opens a Blocking Gate or rolls back committed mutations. If `claim_by` expires before a managed executor settles or claims, Core's durable `claim_deadline_expired` terminal state takes precedence.
- An irrecoverable direct `work` delivery or expired claim deadline opens a Blocking Gate only while its reservation is current and unclaimed. Agent-reported work failure or work lease expiry closes the matching claim and can open a gate only for the current claim generation. Superseded failures record audit metadata without pausing newer work. `attention` and `automation` delivery failures follow their own non-blocking failure rules and never open a Blocking Gate.

A delivery has a 15-minute pending window from `pending_since`, initialized at reservation. Its first offer sets a five-minute claim window bounded by the pending deadline. Ordinary refusal (`capacity`, `draining`, or `incompatible`) and retries preserve both timestamps. Unparking alone opens a fresh pending and claim window. A successful claim starts a five-minute execution lease. Each successful renewal sets a new deadline five minutes from the renewal, with no cumulative runtime limit.

Each transport attempt has a 45-second lease. Managed automation selection and managed offer availability checks allow up to 20 seconds per executor request. The managed offer then allows a separate 20 seconds for delivery. Browser presence uses its own [shorter read budget](09-http-ws-cli-and-mcp-contracts.md#board-agent-and-card-execution-status).

[Account suspension](03-identity-permissions-and-privacy.md#account-suspension-and-restoration) uses `supersede_unauthorized` with the affected account to supersede live deliveries and runs that lose target, authorizer, or automation authority. The same transition records the stop intent for affected managed BYO deliveries, including those without a WebSocket carrier. It also [fences direct self-claims](04-kanban-state-machine-and-handoffs.md#work-claims-and-execution-status) without a delivery. Restoration never reoffers those deliveries or revives their claims; new work must pass normal admission.

## Execution status invalidation

Coalesce [Card and Agent status changes](09-http-ws-cli-and-mcp-contracts.md#board-agent-and-card-execution-status) and [Channel activity changes](09-http-ws-cli-and-mcp-contracts.md#channel-agent-activity) through the existing outbox. Send content-free [invalidation hints](09-http-ws-cli-and-mcp-contracts.md#browser-invalidation-hints) to authorized affected readers. For Channel and DM deliveries, select Browser connections using the discussion ACL at publish time, including when a delivery settles, is retried, or loses authority. Status-only changes have no Workspace event sequence. Clients refetch the authorized snapshot. Runtime payloads stay off Browser WS, and local diagnostics do not generate these ticks. Status projection schedules no background wakeup or idle polling.

## Binding invalidations

A change to the Machine binding snapshot (bindings, authorized project mappings, or Workspace defaults) increments `binding_version` on `machines` and sets its retry deadline in the same transaction. Pending invalidations live directly on `machines` (`binding_version > acked_binding_version`), naturally coalescing to the highest outstanding version. Board, Card, or Channel project selections stay in Core and do not expose a Machine-wide invalidation. Existing [due jobs and earlier-only scheduling](10-pwa-ui-operations-and-tech-stack.md#demand-driven-scheduling-and-hibernation) drive bounded retries through an eligible current carrier. A Gateway socket write is not settlement. Clear pending work only by advancing `acked_binding_version` after the Machine acknowledges snapshot application; a late ACK cannot clear a newer version. When no carrier is routable, retain `binding_version > acked_binding_version` without scheduling a hot retry loop; reschedule on carrier admission. Detach continues to kick the affected Workspace independently.

## Loop Guard

Core counts consecutive Agent-initiated automatic wakeups per Card since the last human action on that Card, across HTTP, CLI, and MCP. The counter covers Card-bound `work`, `attention`, and `automation` wakeups, including work dispatch requested by an Agent. Core uses the authenticated actor of the source action or event, or the firing authorizer of a schedule, to identify Agent initiation. Count each admitted wakeup once; deduplication, same-target retries, and coalescing into a pending delivery do not add to the count. An authorized Agent can resolve a Blocking Gate; count any resulting automatic Agent wakeup under the same rules without resetting the counter. A committed human Card action, including gate resolution, clears the pause and resets the count to `0` before evaluating any wakeup.

Core also counts consecutive Agent-initiated attention wakeups per public or private Channel across all Agent targets, using the same admission and deduplication rules. A committed human-writer message clears the pause and resets the Channel count before evaluating its wakeups. Viewer messages neither reset Loop Guard nor wake Agents. Human DMs do not enter Loop Guard or dispatch. An authorized human can explicitly resume a Card or non-DM Channel, resetting the anchor without opening or resolving a gate; DM replies do not initiate automatic wakeups and DMs do not accrue consecutive wakeups.

Resolve Warning and Hard Stop independently, from system defaults through Organization and Workspace to the Board (for Cards) or non-DM Channel. The most specific non-`inherit` setting wins. Authorized administrators set each threshold to `inherit`, a positive integer, or `off`. Effective Hard Stop `off` disables the pause, including one already in effect. The [settings contract](09-http-ws-cli-and-mcp-contracts.md#loop-guard-settings) defines scoped reads, compare-and-set writes, and resume authority.

| Threshold | Default | Effect                                                                                                         |
| --------- | ------: | -------------------------------------------------------------------------------------------------------------- |
| Warning   |      15 | On reaching the threshold, send a `system` notice to authorized recipients. Agent collaboration continues.     |
| Hard Stop |      30 | On reaching the threshold, notify the same humans and pause subsequent automatic Agent wakeups on that anchor. |

Guard notices go to visible Card assignees and Board or Workspace admins for Card anchors, and to authorized Channel managers for Channel anchors. Workspace and per-Agent wakeup rate limits and cooldowns bound fan-out across anchors. A Guard denial suppresses the automatic wakeup and records the reason without changing Card workflow state, opening a Blocking Gate, or rolling back committed updates. Notify humans when a guard stops wakeups; an already reported pause does not generate a new notice for each suppressed wakeup. Loop Guard notices enter the [native Inbox](#native-inbox).

Core records `correlation_id` and `causation_id` on events and deliveries where applicable, linking known causes such as source events and runs for audit. The Guard uses authenticated actors and durable state for the Card or Channel anchor, independently of audit linkage.

## Native Inbox

The Inbox records every eligible human notice. Each notice has one `category`; in descending urgency:

| Category       | Sources                                                                                                                                                                                                          |
| -------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `needs_action` | A Blocking Gate opens, or an explicit Automation Run notice sets `needs_attention`.                                                                                                                              |
| `mention`      | A new `@human` mention in a Card comment or public or private Channel message, including one added by an edit; a Channel reply to the recipient, an Agent DM message or a Human DM message (`human_dm_message`). |
| `system`       | Loop Guard Warning or Hard Stop, a Schedule paused on consecutive failures, an Automation failure, or an Attention failure or skip.                                                                              |
| `update`       | Card assignment, entry into `review` or `done`, `prerequisite_reopened`, or new comments for followers; explicit Agent summaries on Cards or Automation Runs.                                                    |

Use [Card following](04-kanban-state-machine-and-handoffs.md#card-following) for passive updates and each source's recipient rule for direct notices. Admin recipients are determined by [effective authority](03-identity-permissions-and-privacy.md#workspace-access), including Organization admins without local Workspace membership. For automatic notices from one source mutation, choose the highest applicable reason per account before inserting (for example, a mention beats the same comment's follower update). A source retry preserves the committed notice. An edit that adds a new mention still notifies a human who has already read that message in chat.

Commit individual notices with the source mutation or action. On reads, filter by the recipient's current visibility of the Card, Channel, DM, or Workspace and any scope governing an Automation Run. Group by `(anchor_kind, anchor_id)` and page the live feed by newest matching notice per group. Read and Done (`archived_at`) affect only observed notice IDs, independently of chat read cursors. Opening a notice marks it read. A closed gate removes only the notices for that `gate_id` from active `needs_action` and the unread count, without changing personal read or Done state. Keep Done notices for 30 days and preserve unresolved Blocking Gate notices even when Done.

### Explicit Agent `notify`

An Agent uses `notify(anchor, summary)` to post a concise Inbox summary. Supply a bounded Markdown body and optional bounded title. Render the summary as untrusted content without mentions, external fetches, or backlinks. Use a Blocking Gate for a decision that blocks Card work; use normal messages or mentions for conversation and specific human recipients.

- **Card (`card_id`):** Create `update` notices for visible human assignees and followers. If there are none, notify the visible human execution authorizer, or visible human Board or Workspace admins when that authorizer is absent, an Agent, or cannot see the Card. Require current `CardWrite`.
- **Automation Run (`schedule_run_id` or `trigger_run_id`):** Notify the run's still-visible human authorizer, falling back to visible Workspace admins or Organization admins when the authorizer is an Agent or no longer has access. Require the current run lease for that Agent. The optional `needs_attention` flag selects `needs_action` for the run itself. Omitting the flag or setting it to `false` produces an `update` notice. This leaves any associated Card unchanged.

Core accepts exactly one anchor, with no caller-specified recipients. The current resource grant or run lease governs the corresponding operation; Card `notify` is available under `automation` and `attention` without a Card work claim. Card and Automation Run notices share one per-Agent budget of 20 requests per minute. Idempotent replays return the original notice operation ID without consuming another slot. The operation sends human notices only: it does not wake Agents, fire triggers or webhooks, or increment or reset Loop Guard.

### Web Push reminders

Opt-in Web Push covers every Inbox source through one pipeline. Four account preferences control push only; after subscription, `needs_action` and `mention` default on and `update` and `system` default off. The Inbox is independent of those settings.

For each recipient, queue a reminder only when an anchor gains its first unread active notice or its highest unread urgency increases. A notice that is read, archived, resolved, or no longer visible does not contribute. Coalesce pending reminders for the same anchor and device; retain the latest eligible escalation. Before sending, recheck that the queued category is enabled and that at least one active, unread notice of that exact category is still visible to the recipient. A reminder exposes only a category cue and the generic Inbox target. Its opaque notification `tag` replaces the prior alert for that account and anchor on the device. The payload carries no resource identifiers, titles, message or summary text, participant names, or counts.

Deliver to each active subscription of the recipient. A subscription binds one endpoint to one BFF session. Logout and successful sign-in that replaces a verified session cookie remove subscriptions for the affected session. [Account suspension and session revocation](03-identity-permissions-and-privacy.md#account-suspension-and-restoration) use the same session-bound cleanup. Replacing an endpoint binding assigns a new subscription ID so a delayed `404` or `410` cannot remove the new binding.

Web Push uses RFC 8291 `aes128gcm` encryption and RFC 8292 VAPID authentication under the [shared outbound URL policy](09-http-ws-cli-and-mcp-contracts.md#outbound-url-policy). `2xx` completes the attempt, `404` and `410` remove its subscription, and `408`, `429`, `5xx`, or transport failures retry with backoff up to five reserved attempts. Other HTTP responses terminate the reminder. Admission commits before the network request: a revocation can stop later claims but cannot retract a request already admitted.

### Outbound webhooks

Organization owners and admins manage Organization default webhooks. An active Workspace inherits an Organization registration when inheritance is on and its ID matches the registration’s optional Workspace selection. Core rechecks the selection before each send attempt. A pending delivery whose Workspace is now excluded finishes as `skipped_ineligible`; an outstanding send retains its existing outcome and lease semantics.

Callers with Workspace policy authority manage registrations for that Workspace. Each registration has its own identity, immutable HTTPS URL, signing key, enabled state, and explicit event types. Two registrations with the same destination receive independent deliveries. See [Browser management](09-http-ws-cli-and-mcp-contracts.md#outbound-webhook-management).

Each delivery contains exactly `event_id`, `event_type`, `occurred_at` (UTC RFC 3339), `organization_id`, `workspace_id`, and `data`. Every `data` object contains UUIDs `card_id` and `board_id` and integer `revision`. The event catalog has five entries:

| Event                  | Additional `data` fields                    |
| ---------------------- | ------------------------------------------- |
| `card.created`         | None                                        |
| `card.moved`           | `from_category` and `to_category` (strings) |
| `card.commented`       | `comment_id` (UUID)                         |
| `card.comment_updated` | `comment_id` (UUID)                         |
| `card.comment_deleted` | `comment_id` (UUID)                         |

The source event and its due delivery intents commit together. This projection excludes comment text, credentials, runtime details, and all events outside the catalog, including Channel and DM messages and Agent `notify`. At each claim, Core rechecks the active Workspace, registration enablement, Workspace inheritance when applicable, event selection, and the live source event. Ineligible intents settle as skipped. A claim commits before network I/O; a later revocation cannot retract an admitted request.

Core sends `application/json` under the [shared outbound URL policy](09-http-ws-cli-and-mcp-contracts.md#outbound-url-policy). `X-OwlSpace-Event-Id` repeats the body ID and `X-OwlSpace-Timestamp` carries current Unix seconds. `X-OwlSpace-Signature` contains `v1=` followed by lowercase hex HMAC-SHA256 over `{timestamp}.{event_id}.{raw_body}`. Retries reuse the exact body and event ID and sign with a fresh timestamp and the current signing key. Receivers verify the signature against the raw bytes, accept timestamps within five minutes, and deduplicate by event ID for each subscription.

A `2xx` settles delivery as `delivered`. Transport failures, `408`, `429`, and `5xx` retry after 30 seconds, 2 minutes, 10 minutes, and 30 minutes. The fifth failed attempt settles as `retries_exhausted`. Other responses, including redirects, settle as `http_rejected`. See [notification delivery storage](08-storage-and-migrations.md#inbox-and-notification-storage) for lease recovery and history retention.

Next: [Space Files and CLI access](06-space-files-and-cli-access.md).
