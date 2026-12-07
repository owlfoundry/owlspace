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

The diagram shows category transitions; same-category moves support custom Column workflows. Humans act under their current grants. Agents act under their current grants and supply the current work fence for actions that require an active claim. Every exit from `active` ends its work claim and invalidates its `run_fence`. Exiting `blocked`, including `blocked -> cancelled`, is a [human-only gate resolution](#human-notifications-and-gates).

Follow-up work after `done` normally uses a new linked Card. Reopening `done` or `cancelled` returns the Card to `backlog`; moving it to `ready` is a separate decision. Moving either `ready` or `review` to `active` requires a fresh work claim, the current Card `revision`, and satisfied dependencies. Authorized humans and Agents may claim; to request dispatch from `review`, move the Card to `ready` instead.

## Goals

Goals define what a Board is working toward. A Board can hold several Goals. Its `instructions` describe how Agents operate, and its Cards record the work and evidence for human acceptance.

A Goal has `id`, `workspace_id`, a required `board_id`, `title`, Markdown `description`, `status`, and `revision`. The description records the outcome and its acceptance criteria. Its owning Workspace and Board are immutable. Creation sets `status = active`. Under [Goal write authority](03-identity-permissions-and-privacy.md#goal-authority), an editor may pause an active Goal, resume a paused Goal, accept an active Goal as `achieved`, or cancel either an active or paused Goal. `achieved` and `cancelled` are terminal statuses. Goal management exposes no hard-delete operation.

Goal edits and transitions compare `expected_revision` and advance `revision` on each material change. A stale write returns a conflict with the state the caller is authorized to read. Commit the Goal, audit attribution, and the [Goal change event](05-event-bus-wakeup-and-loop-guard.md#goal-change-events) together. On an archived Board, Goals retain their state and links, become read-only, and are ineligible for [Heartbeat](05-event-bus-wakeup-and-loop-guard.md#heartbeat) reconciliation.

### Card links

A Card can link to one Goal through `goal_id` to organize work and filter evidence for review. A new or replacement link requires current Card write authority and the applicable gate, claim, and revision fences. The target must be an active Goal the caller can read on the same Board and in the same Workspace as the Card. Clearing a link uses the same Card write rules and does not require access to the old Goal. Card and Goal reads still use their own [visibility rules](03-identity-permissions-and-privacy.md#goal-authority).

Changing an existing Card's link advances its `revision` and records Card activity and an event. The link change itself does not change `content_version`, `run_fence`, or the Card's eligibility generation. The link plays no part in readiness, claims, dependency satisfaction, or Goal acceptance. Pausing, accepting, or cancelling a Goal preserves existing links and leaves its Cards unchanged. If a Card moves between Boards, reject an incompatible link unless the same operation explicitly clears it or replaces it with an eligible Goal on the destination Board. The move cannot relocate the Goal or silently discard the link.

## Assignment and work ownership

A Card can have multiple human and Agent assignees. A Card may designate one Agent assignee as its execution Agent (`execution_agent_id`), with a recorded `execution_authorizer_id`. Assignment alone creates no claim. When an explicit add introduces the sole Agent assignee and no execution Agent is set, the add selects that Agent. Otherwise, select or clear the execution Agent explicitly; removing the selected Agent clears the selection unless the same operation selects a replacement.

An authorized Agent with registered `work` support can self-claim from `ready` or `review`. This adds the Agent to the assignees without removing others, selects it as execution Agent with the claim's authorizer, and creates its fresh `work_claim` and `run_fence` in one transaction. A self-claim cannot take over an active claim or another Agent's live work reservation. Reclaim after review follows the same checks as an initial claim.

Changing or removing the execution Agent while `active` returns the Card to `ready` and fences the old claim in the same transaction. Adding or removing non-executing collaborators advances `revision` without changing the work fence or eligibility generation. [Direct dispatch](05-event-bus-wakeup-and-loop-guard.md#direct-deterministic-dispatch) targets the selected execution Agent.

## Dependencies and revisions

- Every material Card mutation compares and increments `revision`; collection ordering also fences on its governing Board/Column revision. Return authorized conflict state. Commit history and event rows with the affected state.
- `blocked_by` is a cross-Board DAG within one Workspace that acts as a **dispatch and claim gate**, not a retroactive lock on running or completed work. Serialize edge changes, reject self-edges and any edge whose target already reaches its source, and reject any new work claim unless all prerequisites satisfy their dependency policy. Each Board configures a default `on_cancel` dependency policy overridable per `blocked_by` edge:
  - **`resolved` (default, Linear-aligned):** Both `done` and `cancelled` satisfy the prerequisite gate, immediately unblocking eligible downstream `ready` Cards (supplying the prerequisite's terminal category and latest cancellation comment in context so the waking Agent can proceed or raise an Agent-to-Human notice or Blocking Gate).
  - **`done_only`:** Only `done` satisfies the prerequisite gate; moving a prerequisite to `cancelled` leaves downstream `ready` Cards waiting, appends a visibility-filtered activity entry, emits `card.prerequisite_cancelled`, and sends a `non_blocking` inbox notice to any human assignee.
- Missing or archived prerequisites never satisfy a dependency. Reject archiving a prerequisite only while it is referenced by a non-terminal (`not in {done, cancelled}`), non-archived downstream Card; once all referencing downstream Cards are terminal or archived, archiving is permitted. Adding a non-cyclic `blocked_by` edge is allowed regardless of downstream Card category: if the downstream Card is `ready` and its dependency eligibility changes, rotate its eligibility generation. Other categories keep their current state and run fence; the gate applies at the next work claim.
- Reopening a terminal prerequisite (`done -> backlog` or `cancelled -> backlog`) is always permitted without rejecting for or cascading into downstream Cards across Boards:
  - Downstream `ready` Cards that were eligible rotate their eligibility generation; any unclaimed or new dispatch waits until prerequisites are satisfied again.
  - Downstream `active` and `review` Cards keep their current category and run fence, append a visibility-filtered `prerequisite_reopened` entry in `card_activity`, emit a `card.prerequisite_reopened` event (which [event triggers](05-event-bus-wakeup-and-loop-guard.md#event-triggers) can subscribe to with prompt-driven steering or triage instructions), and send a `non_blocking` inbox notice to any human assignee under that Card's own visibility.
  - Downstream `done` and `cancelled` Cards remain unchanged (clients may surface a passive indicator that a prerequisite was reopened).
- Rotate the eligibility generation when a Card enters `ready`, changes or loses its execution Agent, or while `ready` changes whether its prerequisites are satisfied. Rotate once for each such transaction. Satisfying the dependency gate emits an eligibility event for each newly eligible `ready` Card with its current generation. A dependency-blocked `ready` Card has no automatic Blocking Gate.

## Human notifications and gates

| Mode           | Effect                                                                                                                                                                            |
| -------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `non_blocking` | Completion, review, or FYI signal; creates an inbox item without pausing automation. Dependencies still follow the Card category.                                                 |
| `blocking`     | Request a decision, approval, or intervention. Move eligible work to the Board's `blocked` Column, open one Blocking Gate, and supersede Card-bound runs in the same transaction. |

Opening a Blocking Gate supersedes the existing runs bound to the Card and invalidates their leases and any work fence. While the gate is open, only [explicit human-requested clarification](05-event-bus-wakeup-and-loop-guard.md#card-attention-and-steering-wakeups) can start a Card-bound Agent run. Agents may read and comment on the gated Card under current grants; all other Agent mutations on that Card are barred. Other resources remain governed by their own grants and operation fences.

Send one inbox item per visible human assignee. If none can see the Card, use visible human Board or Workspace admins who can resolve the gate. An Agent cannot substitute for a human recipient, and routing grants no Card visibility.

An authorized human resolves a Blocking Gate through the BFF against its ID and current Card revision, records the decision, and returns the Card to `ready`, `backlog`, or `cancelled` in the same transaction. A return to `ready` requires satisfied dependencies; the [Loop Guard](05-event-bus-wakeup-and-loop-guard.md#loop-guard) governs any resulting automatic dispatch. A `non_blocking` notification can accompany `done` so downstream work runs while a human reads the handoff.

## Handoffs, comments, and artifacts

Keep immutable workflow audit separate from editable human/Agent discussion:

- **Workflow activity (`card_activity`, strictly append-only):** Records actor and principal kind, Card revision, time, operation, and applicable event reference for category transitions, Column moves, assignments, claims, Blocking Gates, dependency changes, handoff summaries, and comment create/edit/delete audit events.
- **Card comments (`card_comments`, editable and soft-deletable):** Stores Markdown discussion comments and handoff notes on a Card. The author (human Member or authorized Agent) or a Workspace `admin` may edit a comment (updating body, `edited_at`, and `edited_by_principal_id`) or soft-delete it (clearing public body and recording a tombstone `deleted_at`), committing a corresponding `card_activity` audit entry and emitting `card.comment_updated` or `card.comment_deleted`. Notify mentioned or subscribed humans under current visibility. New or edited comments can emit eligible [Card attention wakeups](05-event-bus-wakeup-and-loop-guard.md#card-attention-and-steering-wakeups); deletion does not directly wake an Agent.

Attach versioned `space://` artifacts or display-only HTTPS links. The Core does not fetch external artifact links. Reading a linked file still requires current file authority. Prefer explicit versions for evidence that must remain reproducible.

## Card content versioning

Every Card starts with `content_version = 1` and an immutable snapshot in `card_versions`. The content boundary is title, body (the Card description), and attached artifact references. A mutation that changes any of these increments `content_version` once and commits the new snapshot with the Card revision. Workflow-only mutations can advance `revision` without changing `content_version`. Humans and Agents use this same history for ordinary edits and recurring updates to a living Card.

A snapshot stores the complete Card content, its content version and Card revision, the actor ID and principal kind, and the timestamp. It can also carry a change summary and an optional `schedule_run_id` for audit. Core [validates a supplied ID](08-storage-and-migrations.md#card-content-snapshots) against an active run owned by the calling Agent in the same Workspace, or records it for an in-process managed run. Artifact references do not embed file bytes or confer file access.

Authorized readers can list retained versions, read a snapshot, and diff two retained versions. Restoring a retained version requires current content-edit authority and the expected current Card `revision`. A content-changing restore appends a new latest snapshot; an already identical restore is a no-op. A restore preserves current workflow state and never rewrites history. Active work remains subject to its claim and run fences.

Retention applies a rolling `max_versions_per_card` cap and optional `version_retention_days`. The asynchronous [maintenance sweep](08-storage-and-migrations.md#recovery-and-retention) prunes excess or expired versions after checking live references. The current latest version and any version referenced by an open Blocking Gate or active run survive both limits. History and diffs are available for retained versions only.

Next: [event bus, wakeup, and Loop Guard](05-event-bus-wakeup-and-loop-guard.md).
