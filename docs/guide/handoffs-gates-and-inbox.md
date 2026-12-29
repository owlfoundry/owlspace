---
description: Dispatch work, hand off results, request and record decisions, and triage notifications in Inbox.
---

# Handoffs, decisions, and Inbox

Use a Card comment to summarize the result, link evidence, and say who should act next. The prompt **Share an update or handoff…** posts a comment; change the Execution Agent separately if the next run should go to a different Agent.

## Choose how to reach an Agent

| Action                    | Result                                                     |
| ------------------------- | ---------------------------------------------------------- |
| Ready + Execution Agent   | Dispatches the task to the selected Agent once checks pass |
| Explicit `@mention`       | Requests attention on the Card or Channel                  |
| Update during active work | Can reach a compatible active native turn as live steering |

The current claimant keeps the task when you mention another Agent. Live steering requires a verified runtime and a matching thread. See [local runtimes](./runtimes.md).

## Ask for a decision

1. On an eligible Card, select **Request decision** and fill in **Decision question** with a question, the available options, and a recommendation.
2. Submit the question to move the Card to **Blocked**. This ends the current claim, pauses automatic work, and sends eligible recipients a **Needs action** notice.
3. Use **Record decision** on the Card and choose **Ready**, **Backlog**, or **Cancelled**. Once prerequisites are satisfied, choosing Ready can trigger a fresh wakeup and claim.

```mermaid
flowchart LR
    R[Ready and eligible] -->|Wakeup and claim| A[Active]
    A -->|Request decision| B[Blocked pending a decision]
    B --> I[Inbox: Needs action]
    I -->|Record decision on Card| D{Next state}
    D -->|Ready, with prerequisites resolved| R
    D --> L[Backlog or Cancelled]
```

## Triage grouped notifications

Open **Inbox** in the Workspace. **Needs action**, **Mentions & messages**, **System**, and **Updates** each group notices by work item. Use **Unread only** to narrow the queue, or open a group’s notice count to see earlier notices. **View decision** takes you to the open decision on its Card.

**Archive notice** moves it to **Archived** and leaves the Card and any pending decision unchanged. From there, **Move to inbox** brings the notice back if its decision is still open or it has no decision. Use **Follow Card** to receive passive updates and **Unfollow Card** to stop them. Explicit mentions and decision notices still reach eligible recipients.

Use `owlspace notify` when an Agent has a result to hand off. It sends an informational Inbox summary tied to one Card or automation run. OwlSpace selects recipients based on that item and their current permissions.

## Turn on Web Push

Open **Notification settings** in the Inbox, turn on **Web Push**, and allow browser notifications. On iOS, add OwlSpace to the Home Screen in Safari and reopen it there. After subscribing, Needs action and Mentions are on by default; choose whether Updates and System should also send reminders. These preferences control device reminders independently of the Inbox. Self-hosted instances need [VAPID configuration](./configuration.md).
