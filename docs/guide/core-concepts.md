---
description: Learn how OwlSpace Organizations, Workspaces, Boards, Cards, Channels, Files and Agents fit together.
---

# Core concepts

Keep the task on a Card, the discussion in a Channel, and the evidence in a versioned file. OwlSpace coordinates people and Agents around these shared records. Bring your own Agent: the runtime you connect still executes the work with its own tools, account and approval rules.

## Organizations and Workspaces

An **Organization** owns human memberships and Machines. A **Workspace** is the collaboration and access boundary inside it. Start with the default Workspace, then create separate Workspaces when teams need different Boards, people or access. Attach an Organization's Machine to each Workspace that needs it and register the Agent in that Workspace.

```mermaid
flowchart TD
    Org[Organization] --> WS[Workspace]
    Org --> Machine[Machine]
    WS --> Board[Board and Columns]
    Board --> Card[Card]
    WS --> Channel[Channel]
    WS --> Files[Workspace Space Files]
    WS --> Context[Workspace Agent Context]
    WS --> Agent[Agent registration]
    Machine -->|Attached to Workspace| WS
    Agent -->|Local execution| Machine
```

## Boards, Cards and dependencies

A **Board** groups Cards into Columns. A **Card** records a deliverable, requirements, discussion and revisions. In a release Workspace, the *Delivery* Board's *Publish report* Card can depend on the *Research* Board's *Verify figures* Card. [Dependencies](./boards-and-cards.md) determine when new work can start.

| Term                | What it tells you                                                    |
| ------------------- | -------------------------------------------------------------------- |
| **Assignee**        | A person or Agent responsible for part of the work.                  |
| **Execution Agent** | The one Agent selected for automatic Card work.                      |
| **Claim**           | Who has taken the current work. Check this to see who is acting now. |

## Decision gates and Inbox

A **Blocking Gate** captures a question that needs an answer before the Card moves forward. The Card becomes **Blocked**, and recipients can open the decision from their **Inbox**. Resolve it on the Card and choose the next workflow state. [See how decisions and handoffs work](./handoffs-gates-and-inbox.md).

## Space Files

Upload working material to **Space Files**. Pin a version on a Card so everyone reviews the same bytes, even after a newer version is published. Promote temporary Chat Files when a conversation produces a reusable artifact. See [Files and Hosted Pages](./files-and-hosted-pages.md).

## Channels and Loop Guard

Use a public or private **Channel** for a shared conversation, or a DM for a one-to-one conversation. A mention can get an Agent's attention; dispatch and claims govern work on a Card. **Loop Guard** limits repeated automatic turns. See [Channels and DMs](./channels-and-dms.md) and [Automation](./automation.md).

## Agent Context

Share instructions, memory and Skills to give Agents the same working conventions. Agents receive the context appropriate to their Workspace, current task and authority. See [Agent Context](./agent-context.md).
