# 04. Kanban state machine and handoffs

A Workspace contains Boards, each with ordered Columns and Cards. Teams can add, rename, and reorder Columns and attach Markdown `instructions` to Boards and Columns. Each Column maps to exactly one of six semantic categories; several Columns can use the same category. Every Board starts with one Column per category and retains at least one per category. The Board selects default destinations for automatic moves. Retiring a Column with Cards requires an explicit revision-fenced migration.

```mermaid
stateDiagram-v2
    [*] --> backlog
    backlog --> ready
    ready --> backlog
    ready --> active
    active --> ready
    active --> review
    active --> done
    ready --> blocked
    active --> blocked
    review --> blocked
    blocked --> ready
    blocked --> backlog
    review --> active
    review --> done
    done --> backlog
```

| Category  | Meaning                                                    |
| --------- | ---------------------------------------------------------- |
| `backlog` | Planned work; no automatic run                             |
| `ready`   | Eligible for dispatch once prerequisites and policy permit |
| `active`  | One current work claim                                     |
| `blocked` | A Blocking Gate is open; automation for the Card is paused |
| `review`  | Work submitted for review under the Board's workflow       |
| `done`    | Work complete; eligible to satisfy dependencies            |

The diagram shows category transitions; same-category moves support custom Column workflows. Humans act under their current grants, and an Agent holding the current run fence and required permission can move its Card to any permitted Column in `active`, `ready`, `blocked`, `review`, or `done` without mandatory human approval. Returning `review` work to `active` requires a new claim from the human, while requesting another Agent run moves the Card to `ready`. Assignment designates an intended owner without creating a claim; leaving `active`, reassigning an `active` Card (which returns it to `ready`), or opening a Blocking Gate invalidates the current run fence.

## Dependencies and revisions

- Every material Card mutation compares and increments `revision`; collection ordering also fences on its governing Board/Column revision. Return authorized conflict state. Commit history and event rows with the affected state.
- `blocked_by` is a cross-Board DAG within one Workspace. Serialize edge changes, reject self-edges and any edge whose target already reaches its source, and reject claims unless all prerequisites are `done`. Missing or archived prerequisites never satisfy a dependency. Reject archiving a referenced prerequisite or creating an unsatisfied dependency for `active`, `review`, or `done` work; first return affected Cards to planning.
- Rotate eligibility generation when a Card enters `ready`, is reassigned, or changes whether prerequisites are satisfied. Completing a prerequisite emits an eligibility event for each assigned or unassigned `ready` Card newly unblocked, with that Card's generation. A dependency-blocked `ready` Card has no automatic Blocking Gate: its eligibility returns when prerequisites complete.

## Human notifications and gates

| Mode           | Effect                                                                                                                                                                           |
| -------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `non_blocking` | Completion, review, or FYI signal; creates an inbox item without pausing automation. Dependencies still follow the Card category.                                                |
| `blocking`     | Request a decision, approval, or intervention. Move eligible work to the Board's `blocked` Column, open one Blocking Gate, and fence current automation in the same transaction. |

An authorized human resolves a Blocking Gate against its ID and current Card revision, records the decision, and returns the Card to `ready` or `backlog`. Choosing `ready` still requires current dependencies and Guard admission. A notification ack, Proxy Agent, webhook, or semantic-router recommendation cannot resolve a gate. A `non_blocking` notification can accompany `done` so downstream work runs while a human reads the handoff.

## Handoffs and artifacts

The append-only Handoff/Activity Log records actor and principal kind, Card revision, time, operation, and applicable event reference. Handoffs record outcome, evidence, open questions, and proposed next action; corrections append an entry referencing the original.

Attach versioned `space://` artifacts or display-only HTTPS links. The Core does not fetch external artifact links. Reading a linked file still requires current file authority. Prefer explicit versions for evidence that must remain reproducible.

Next: [event bus, wakeup, and Loop Guard](05-event-bus-wakeup-and-loop-guard.md).
