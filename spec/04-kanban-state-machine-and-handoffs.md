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

| Category    | Meaning                                                          |
| ----------- | ---------------------------------------------------------------- |
| `backlog`   | Planned work; no automatic run                                   |
| `ready`     | Eligible for dispatch once prerequisites and policy permit       |
| `active`    | One current work claim                                           |
| `blocked`   | A Blocking Gate is open; automation for the Card is paused       |
| `review`    | Work submitted for review under the Board's workflow             |
| `done`      | Work complete; terminal state that satisfies dependencies        |
| `cancelled` | Work abandoned; terminal state (dependency relief configurable)  |

The diagram shows category transitions; same-category moves support custom Column workflows. Humans act under their current grants, and an Agent holding the current run fence and required permission can move its Card to any permitted Column in `active`, `ready`, `blocked`, `review`, `done`, or `cancelled` without mandatory human approval. Moving a Card to `cancelled` invalidates any active run fence and closes any open Blocking Gate. Follow-up work after `done` should normally create a new linked Card; reopening `done -> backlog` or `cancelled -> backlog` requires an explicit planning step before returning to `ready`, preventing accidental automatic Agent dispatch. Returning `review` work to `active` (`review -> active`) requires a fresh work claim under the Card's current `revision` fence and is permitted for either an authorized human or an authorized Agent; requesting a queued dispatch instead moves the Card to `ready`. An authorized Agent woken by a [Card attention wakeup](05-event-bus-wakeup-and-loop-guard.md#card-attention-and-steering-wakeups) may inspect current state and no-op, post comments or artifacts, or transition the Card within its grants (including claiming `review -> active`, claiming eligible `ready -> active`, or advancing `review -> done`), subject to the same optimistic `revision` fence, dependency gates, and Blocking Gate rules. Assignment designates an intended owner without creating a claim; leaving `active`, reassigning an `active` Card (which returns it to `ready`), or opening a Blocking Gate invalidates the current run fence.

## Dependencies and revisions

- Every material Card mutation compares and increments `revision`; collection ordering also fences on its governing Board/Column revision. Return authorized conflict state. Commit history and event rows with the affected state.
- `blocked_by` is a cross-Board DAG within one Workspace that acts as a **dispatch and claim gate**, not a retroactive lock on running or completed work. Serialize edge changes, reject self-edges and any edge whose target already reaches its source, and reject claims (`ready -> active`) unless all prerequisites satisfy their dependency policy. Each Board configures a default `on_cancel` dependency policy overridable per `blocked_by` edge:
  - **`resolved` (default, Linear-aligned):** Both `done` and `cancelled` satisfy the prerequisite gate, immediately unblocking eligible downstream `ready` Cards (supplying the prerequisite's terminal category and latest cancellation comment in context so the waking Agent can proceed or raise an Agent-to-Human notice or Blocking Gate).
  - **`done_only`:** Only `done` satisfies the prerequisite gate; moving a prerequisite to `cancelled` leaves downstream `ready` Cards waiting, appends a visibility-filtered activity entry, emits `card.prerequisite_cancelled`, and sends a `non_blocking` inbox notice to any human assignee.
- Missing or archived prerequisites never satisfy a dependency. Reject archiving a prerequisite only while it is referenced by a non-terminal (`not in {done, cancelled}`), non-archived downstream Card; once all referencing downstream Cards are terminal or archived, archiving is permitted. Adding a non-cyclic `blocked_by` edge is allowed regardless of downstream Card category: if the downstream Card is `ready`, rotate its eligibility generation; if it is already `active`, `review`, `done`, or `cancelled`, keep its current category and run fence intact and apply the gate on its next `ready -> active` admission.
- Reopening a terminal prerequisite (`done -> backlog` or `cancelled -> backlog`) is always permitted without rejecting for or cascading into downstream Cards across Boards:
  - Downstream `ready` Cards rotate their eligibility generation so unclaimed or new dispatches wait until prerequisites are satisfied again.
  - Downstream `active` and `review` Cards keep their current category and run fence, append a visibility-filtered `prerequisite_reopened` entry in `card_activity`, emit a `card.prerequisite_reopened` event (which [event triggers](05-event-bus-wakeup-and-loop-guard.md#event-triggers) can subscribe to with prompt-driven steering or triage instructions), and send a `non_blocking` inbox notice to any human assignee under that Card's own visibility.
  - Downstream `done` and `cancelled` Cards remain unchanged (clients may surface a passive indicator that a prerequisite was reopened).
- Rotate eligibility generation when a Card enters `ready`, is reassigned, or changes whether prerequisites are satisfied. Satisfying a prerequisite emits an eligibility event for each assigned or unassigned `ready` Card newly unblocked, with that Card's generation. A dependency-blocked `ready` Card has no automatic Blocking Gate: its eligibility returns when prerequisites satisfy policy.

## Human notifications and gates

| Mode           | Effect                                                                                                                                                                           |
| -------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `non_blocking` | Completion, review, or FYI signal; creates an inbox item without pausing automation. Dependencies still follow the Card category.                                                |
| `blocking`     | Request a decision, approval, or intervention. Move eligible work to the Board's `blocked` Column, open one Blocking Gate, and fence current automation in the same transaction. |

An open Blocking Gate fences runs bound to the Card and prevents automated mutations of the Card until resolution. [Schedules and event triggers](05-event-bus-wakeup-and-loop-guard.md#automation-runs-and-failures) apply that fence without pausing unrelated Board or Workspace runs.

An authorized human resolves a Blocking Gate against its ID and current Card revision, records the decision, and returns the Card to `ready`, `backlog`, or `cancelled` (closing the gate; `blocked -> cancelled` is a human-only gate-closing transition disallowed for Agents and PATs). Choosing `ready` still requires current dependencies and Guard admission. A `non_blocking` notification can accompany `done` so downstream work runs while a human reads the handoff.

## Handoffs, comments, and artifacts

Keep immutable workflow audit separate from editable human/Agent discussion:

- **Workflow activity (`card_activity`, strictly append-only):** Records actor and principal kind, Card revision, time, operation, and applicable event reference for category transitions, Column moves, assignments, claims, Blocking Gates, dependency changes, handoff summaries, and comment create/edit/delete audit events.
- **Card comments (`card_comments`, editable and soft-deletable):** Stores Markdown discussion comments and handoff notes on a Card. The author (human Member or authorized Agent) or a Workspace `admin` may edit a comment (updating body, `edited_at`, and `edited_by_principal_id`) or soft-delete it (clearing public body and recording a tombstone `deleted_at`), committing a corresponding `card_activity` audit entry, emitting `card.comment_updated` or `card.comment_deleted`, notifying mentioned or subscribed human principals, and emitting eligible [Card attention wakeups](05-event-bus-wakeup-and-loop-guard.md#card-attention-and-steering-wakeups) for mentioned or assigned Agents without altering Card ownership or active run fences.

Attach versioned `space://` artifacts or display-only HTTPS links. The Core does not fetch external artifact links. Reading a linked file still requires current file authority. Prefer explicit versions for evidence that must remain reproducible.

## Card content versioning

Every Card starts with `content_version = 1` and an immutable snapshot in `card_versions`. The content boundary is title, body (the Card description), and attached artifact references. A mutation that changes any of these increments `content_version` once and commits the new snapshot with the Card revision. Workflow-only mutations can advance `revision` without changing `content_version`. Humans and Agents use this same history for ordinary edits and recurring updates to a living Card.

A snapshot stores the complete Card content, its content version and Card revision, the actor ID and principal kind, and the timestamp. It can also carry a change summary and the originating `schedule_run_id` from the server-issued execution context. Artifact references do not embed file bytes or confer file access.

Authorized readers can list retained versions, read a snapshot, and diff two retained versions. Restoring a retained version requires current content-edit authority and the expected current Card `revision`. A content-changing restore appends a new latest snapshot; an already identical restore is a no-op. A restore preserves current workflow state and never rewrites history. Active work remains subject to its claim and run fences.

Retention applies a rolling `max_versions_per_card` cap and optional `version_retention_days`. The asynchronous [maintenance sweep](08-storage-and-migrations.md#recovery-and-retention) prunes excess or expired versions after checking live references. The current latest version and any version referenced by an open Blocking Gate or active run survive both limits. History and diffs are available for retained versions only.

Next: [event bus, wakeup, and Loop Guard](05-event-bus-wakeup-and-loop-guard.md).
