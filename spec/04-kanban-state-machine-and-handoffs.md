# 04. Kanban state machine and handoffs

A Workspace contains Boards, each with ordered Columns and Cards. Teams can add, rename, and reorder Columns and attach Markdown `instructions` to Boards and Columns. Each Column maps to exactly one of seven semantic categories; several Columns can use the same category. Every Board starts with one Column per category and retains at least one per category. The Board selects default destinations for automatic moves. Retiring a Column with Cards requires an explicit revision-fenced migration.

```mermaid
stateDiagram-v2
    [*] --> backlog
    backlog --> ready
    backlog --> cancelled
    ready --> backlog
    ready --> active
    ready --> blocked
    ready --> cancelled
    active --> ready
    active --> review
    active --> done
    active --> blocked
    active --> cancelled
    review --> blocked
    review --> ready
    review --> active
    review --> done
    review --> cancelled
    blocked --> ready
    blocked --> backlog
    blocked --> cancelled
    done --> backlog
    cancelled --> backlog
```

| Category    | Meaning                                                             |
| ----------- | ------------------------------------------------------------------- |
| `backlog`   | Planned work; no automatic run                                      |
| `ready`     | Eligible for dispatch once prerequisites and policy permit          |
| `active`    | One current work claim                                              |
| `blocked`   | Waiting on a blocker or decision; automatic work dispatch is paused |
| `review`    | Work submitted for review under the Board's workflow                |
| `done`      | Work complete; terminal state that satisfies dependencies           |
| `cancelled` | Work abandoned; terminal state that satisfies dependencies          |

The diagram shows category transitions; same-category moves support custom Column workflows. Human and Agent colleagues use the same `CardWrite` permission and current Card `revision` for normal workflow moves through the PWA, CLI, or MCP under each surface’s credentials. Agents supply the current work fence for actions that require an active claim. Every exit from `active` ends its work claim and invalidates its `run_fence`. A normal move from `blocked` to `ready`, `backlog`, or `cancelled` closes the open gate in the same transaction.

Follow-up work after `done` normally uses a new linked Card. Reopening `done` or `cancelled` returns the Card to `backlog`; moving it to `ready` is a separate decision. Moving either `ready` or `review` to `active` requires a fresh work claim, the current Card `revision`, and satisfied dependencies. Authorized humans and Agents may claim; to request dispatch from `review`, move the Card to `ready` instead.

## Card organization

Card titles contain 1–512 Unicode scalar values after trimming whitespace.

Priority is `none` (default), `low`, `medium`, `high`, or `urgent`. A Card may reference one parent (`parent_card_id`) across Boards within its Workspace. Attaching a parent requires a live Card. Under the Workspace lock, reject self-parenting and cycles by traversing the full ancestor chain, including archived ancestors. Archiving a parent preserves its children, their links, and their revisions. Hierarchy is organizational; only the dependency graph gates downstream work.

`sub_cards_total` counts non-archived direct children across Boards, independent of query filters. `sub_cards_done` counts the subset in `done` or `cancelled`. Creating, reparenting, moving, or archiving a child can change these projections without writing the parent.

A Card can reference one Workspace Milestone and any set of Workspace Labels. Milestones carry a name, description, optional target date, and status (`planned`, `active`, `completed`, or `cancelled`). Entering `completed` records completion time; remaining completed preserves it, and leaving clears it. Archival is independent of status. Labels carry a name, a description of up to 2,000 Unicode characters, and a six-digit hex color. Label names are case-insensitively unique per Workspace, including archived Labels.

Archiving a Milestone or Label preserves existing Card attachments and prevents new ones. Card writes can keep or explicitly remove archived attachments. Priority, parent, Milestone, and Label edits alone neither rotate work eligibility nor wake an Agent. An effective metadata edit advances the Card revision and records one activity entry and replay event; a no-op changes neither.

## Saved Views

A Saved View stores typed Card filters and display settings in a Workspace; it may be anchored to one Board. A personal view is owned by a readable human account, including a Viewer. A shared view is readable by Workspace readers and editable by Workspace writers. Each anchor (the Workspace or one Board) resolves a personal default first, then its shared default, then the built-in view. Setting the shared default or deleting another creator's shared view requires Workspace policy authority.

Categories and priorities match any supplied value; Labels match any supplied attachment. Milestone modes select any, no Milestone, explicit IDs, or a non-archived active Milestone. Assignee modes select any, no assignee, explicit IDs, or the current principal (`me`). A human without a local principal has no `me` matches; for an Agent, `me` is the Agent itself. Each `ids` mode requires a non-empty list of corresponding IDs, and other modes reject those IDs. A dependency is blocked if any prerequisite is unsatisfied by workflow rules. Terminal completion age restricts only `done` and `cancelled`.

Display selects Board or list layout and groups by none, Board, Column, category, priority, or Milestone. Sort by ascending position or Card number, or descending priority or update time; Card ID breaks ties. Hiding sub-cards selects only roots. Collapsing retains all matching Cards: the client nests visible children under visible parents and displays other matching children at the root. The built-in view uses a Board layout grouped by Column and sorted by position, excludes archived Cards, includes terminal Cards completed within 14 days, and collapses sub-cards.

## Terminal auto-archive

A Card records `completed_at` on entering `done` or `cancelled`, including cancellation through a Blocking Gate, and clears it on reopen to `backlog`. Same-category moves and metadata edits preserve it. The Workspace sets an age of 1–3,650 days or disables auto-archive. Each Board inherits, disables it, or uses an override in the same range. Each day is 24 elapsed hours.

[Maintenance](08-storage-and-migrations.md#recovery-and-retention) archives only live terminal Cards that meet the effective age and have no non-archived, non-terminal dependent. `backlog` never auto-archives. The archive preserves completion time, hierarchy, and attachments. It advances the Card and Column revisions and records `archived` activity with the internal `system` actor, reason `auto_archive`, completion time, and effective threshold.

## Assignment and work ownership

A Card can have multiple human and Agent assignees. A Card may designate one Agent assignee as its execution Agent (`execution_agent_id`), with a recorded `execution_authorizer_id`. Assignment alone creates no claim. When an explicit add introduces the sole Agent assignee and no execution Agent is set, the add selects that Agent. Otherwise, select or clear the execution Agent explicitly; removing the selected Agent clears the selection unless the same operation selects a replacement.

An authorized Agent with registered `work` support can self-claim from `ready` or `review`. This adds the Agent to the assignees without removing others, selects it as execution Agent with the claim's authorizer, and creates its fresh `work_claim` and `run_fence` in one transaction. A self-claim cannot take over an active claim or another Agent's live work reservation. Reclaim after review follows the same checks as an initial claim.

Changing or removing the execution Agent while `active` returns the Card to `ready` and fences the old claim in the same transaction. Adding or removing non-executing collaborators advances `revision` without changing the work fence or eligibility generation. [Direct dispatch](05-event-bus-wakeup-and-loop-guard.md#direct-deterministic-dispatch) targets the selected execution Agent.

### Work claims and execution status

Account suspension permanently invalidates each affected direct self-claim, even without a delivery. Under the same Workspace and claim fences, replace its `run_fence` with a fresh UUID that is never issued to an executor. Keep the Card `active`; a member with the usual authority can move it out so it can be claimed again. Suspension and restoration do not move, reopen, or reassign the Card.

Card workflow state and Agent task execution state are independent. The latter reports what the executor observed and never gates a workflow transition. An authorized move of a stuck Card out of `active` closes and fences the current work claim, advances the Card revision, and records the move normally. Moving to `ready` creates a new eligibility generation and can dispatch under the normal rules. A workflow move does not prove the old invocation stopped or undo its external effects. A stale claim cannot renew, settle, or apply fenced changes to the successor.

## Dependencies and revisions

- Every material Card mutation compares and increments `revision`; collection ordering also fences on its governing Board/Column revision. Return authorized conflict state. Commit history and event rows with the affected state.
- `blocked_by` is a cross-Board DAG within one Workspace that acts as a **dispatch and claim gate**, not a retroactive lock on running or completed work. Serialize edge changes, reject self-edges and any edge whose target already reaches its source, and reject any new work claim unless all prerequisites are satisfied. Both `done` and `cancelled` satisfy the prerequisite gate (`resolved`, Linear-aligned), immediately unblocking eligible downstream `ready` Cards (supplying the prerequisite's terminal category and latest cancellation comment in context when cancelled so the waking Agent can proceed or raise a human notice or Blocking Gate).
- Missing or archived prerequisites never satisfy a dependency. Reject archiving a prerequisite only while it is referenced by a non-terminal (`not in {done, cancelled}`), non-archived downstream Card; once all referencing downstream Cards are terminal or archived, archiving is permitted. Adding a non-cyclic `blocked_by` edge is allowed regardless of downstream Card category: if the downstream Card is `ready` and its dependency eligibility changes, rotate its eligibility generation. Other categories keep their current state and run fence; the gate applies at the next work claim.
- Reopening a terminal prerequisite (`done -> backlog` or `cancelled -> backlog`) is always permitted without rejecting for or cascading into downstream Cards across Boards:
  - Downstream `ready` Cards that were eligible rotate their eligibility generation; any unclaimed or new dispatch waits until prerequisites are satisfied again.
  - Downstream `active` and `review` Cards keep their current category and run fence, append a visibility-filtered `prerequisite_reopened` entry in `card_activity`, emit a `card.prerequisite_reopened` event (which [event triggers](05-event-bus-wakeup-and-loop-guard.md#event-triggers) can subscribe to with prompt-driven steering or triage instructions), and project an Inbox `update` under the downstream Card's own visibility and [following rules](#card-following).
  - Downstream `done` and `cancelled` Cards remain unchanged (clients may surface a passive indicator that a prerequisite was reopened).
- Rotate the eligibility generation when a Card enters `ready`, changes or loses its execution Agent, or while `ready` changes whether its prerequisites are satisfied. Rotate once for each such transaction. Satisfying the dependency gate emits an eligibility event for each newly eligible `ready` Card with its current generation. A dependency-blocked `ready` Card has no automatic Blocking Gate.

## Notifications and Blocking Gates

A Blocking Gate requests a decision or intervention. Opening one moves eligible work to the Board's `blocked` Column and pauses automatic work dispatch in the same transaction. Any human or Agent with `CardWrite` can open or resolve a gate at the current Card `revision` through the PWA, CLI, or MCP under the surface’s credential rules. Entering `blocked` from `active` ends the current claim under the normal transition rule. The visible gate identifies the opening human account or Agent principal when available; the opener is distinct from the recipients who can resolve it.

Resolution moves the Card to `ready`, `backlog`, or `cancelled` and closes the current gate atomically. If supplied, an expected gate ID must match the open gate. Record the actor (`member` or `agent`) and any resolution note in `card_activity`. Returning to `ready` requires satisfied dependencies; the [Loop Guard](05-event-bus-wakeup-and-loop-guard.md#loop-guard) governs any resulting automatic dispatch.

Opening a gate creates a [`needs_action` notice](05-event-bus-wakeup-and-loop-guard.md#native-inbox) for every visible human assignee, including read-only assignees as FYI. If none has `CardWrite`, also notify visible humans with effective Board or Workspace admin authority and `CardWrite`, including Organization owners and admins with that authority. At least one recipient can resolve the gate. Closing the gate resolves only the notices for that `gate_id`. Inbox Done is personal state and cannot close a gate. Agents learn about blockers through [`@Agent` mentions](05-event-bus-wakeup-and-loop-guard.md#card-attention-and-steering-wakeups) or authorized [event triggers](05-event-bus-wakeup-and-loop-guard.md#event-triggers).

### Card following

Creating a Card, being assigned to it, or commenting on it automatically follows it for that human. A human with `CardRead` can explicitly follow or unfollow, overriding automatic following. Unfollowing suppresses passive Card `update` notices; direct `@human` mentions and Blocking Gate notices still arrive. Follow changes are personal: they leave Card `revision`, `card_activity`, and Loop Guard unchanged.

## Handoffs, comments, and artifacts

Keep immutable workflow audit separate from editable human/Agent discussion:

- **Workflow activity (`card_activity`, strictly append-only):** Immutable audit and change log recording actor and principal kind, Card revision, time, operation, field-level change summaries (for title, description/body, attached artifacts, category transitions, Column moves, assignments, claims, Blocking Gates, dependency changes, handoff summaries, and comment create/edit/delete audit events), and applicable event or `schedule_run_id` references.
- **Card comments (`card_comments`, editable and soft-deletable):** Stores Markdown discussion comments and handoff notes on a Card. The author (human Member or authorized Agent) or a Workspace `admin` may edit a comment (updating body, `edited_at`, and `edited_by_principal_id`) or soft-delete it (clearing public body and recording a tombstone `deleted_at`), committing a corresponding `card_activity` audit entry and emitting `card.comment_updated` or `card.comment_deleted`. Project newly added human mentions and eligible follower updates under the [Inbox rules](05-event-bus-wakeup-and-loop-guard.md#native-inbox). New or edited comments can emit eligible [Card attention wakeups](05-event-bus-wakeup-and-loop-guard.md#card-attention-and-steering-wakeups); deletion does not directly wake an Agent.

Card comments can carry temporary [Chat Files](06-space-files-and-cli-access.md#chat-files). Soft-deleting a comment tombstones its attachments, releases their temporary quota, and enqueues payload GC in the same transaction. Attach versioned `space://` artifacts or display-only HTTPS links for durable handoffs. The Core does not fetch external artifact links. Reading a linked file still requires current file authority. Prefer explicit [Space Files versions](06-space-files-and-cli-access.md) for immutable evidence that must remain reproducible.

## Structured Card links

Each Card receives an immutable, monotonically allocated `card_number` in its Workspace (`#1`, `#2`, …). The number stays with the Card across Board moves and remains a stable reference alongside `card_id`.

On a Channel message or Card comment create or edit, Core scans the parsed Markdown for `#<digits>` and same-origin [canonical Card URLs](10-pwa-ui-operations-and-tech-stack.md#canonical-paths). Skip fenced code and inline code. Resolve each reference within the owner's Workspace and under the author's current Card read authority. Unresolved or inaccessible body references remain plain content. Merge the matches with explicit Card references into structured links. Record provenance as `body_ref`, `explicit`, or `created_from_message`; the last source records a Card created directly from a Channel message, including a DM.

Edits recompute body-derived links, with explicit links changed only when explicitly supplied. The link recorded by Card creation survives later edits. A message or comment can link up to 768 distinct target Cards across all sources; several sources for the same Card count once. Core rejects writes that would exceed the bound, including creation of a Card from a full message.

Both directions resolve under the caller's current access to the Card and to the originating message or comment. Soft-deleted comments no longer contribute visible links. See [storage](08-storage-and-migrations.md#channel-storage) and [API projections](09-http-ws-cli-and-mcp-contracts.md#channels-messages-and-card-links).

Next: [event bus, wakeup, and Loop Guard](05-event-bus-wakeup-and-loop-guard.md).
