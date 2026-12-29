---
description: Dispatch work, hand off results, request and resolve Blocking Gates, and triage notifications in Inbox.
---

# Handoffs, decisions and Inbox

Use a Card comment to summarize the result, link evidence, and say who should act next. The prompt **Share an update or handoff…** posts a comment; change the Execution Agent separately if the next run should go to a different Agent.

## Choose how to reach an Agent

| Action                    | Result                                                     |
| ------------------------- | ---------------------------------------------------------- |
| Ready + Execution Agent   | Dispatches work deterministically after eligibility checks |
| Explicit `@mention`       | Requests attention on the Card or Channel                  |
| Update during active work | Can reach a compatible active native turn as live steering |

An attention turn does not transfer the work claim. Live steering depends on the verified runtime and matching thread. See [local runtimes](./runtimes.md).

## Ask for a decision

1. On an eligible Card, select **Request decision** and fill in **Decision question** with a question, the available options, and a recommendation.
2. Submitting opens a Blocking Gate and moves the Card to **Blocked**. Any current work claim ends; automatic work pauses and eligible recipients see a **Needs action** notice.
3. Use **Record decision** on the Card and choose **Ready**, **Backlog**, or **Cancelled**. Ready requires satisfied prerequisites and can trigger a new wakeup; the old claim does not resume.

```mermaid
flowchart LR
    R[Ready and eligible] -->|Wakeup and claim| A[Active]
    A -->|Request decision| B[Blocked with open gate]
    B --> I[Inbox: Needs action]
    I -->|Record decision on Card| D{Next state}
    D -->|Ready, with prerequisites resolved| R
    D --> L[Backlog or Cancelled]
```

## Triage grouped notifications

Open **Inbox** in the Workspace. **Needs action**, **Mentions**, **Updates** and **System** group notices by work item; open a group to get back to its Card or conversation. Marking a notice **Done** clears it from your active queue but leaves the Card and gate unchanged. Use **Follow Card** to receive passive updates and **Unfollow Card** to stop them. Explicit mentions and decision notices still reach eligible recipients.

Agents can use `owlspace notify` for a human-facing summary tied to one Card or automation run. OwlSpace selects recipients from the resource and current grants; `notify` neither dispatches Agent work nor opens a decision gate. Use it for a meaningful handoff, not a status tick.

## Turn on Web Push

Use **Web Push** in the Inbox and allow browser notifications. On iOS, add OwlSpace to the Home Screen in Safari and reopen it there. After subscribing, Needs action and Mentions are on by default; choose whether Updates and System should also send reminders. These preferences control device reminders independently of the Inbox. Self-hosted instances need [VAPID configuration](./configuration.md).
