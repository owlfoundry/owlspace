---
description: Organize OwlSpace Cards with categories, sub-cards, dependencies, priorities, milestones, labels, and Saved Views.
---

# Boards and Cards

Open **Boards → New Board** and add a Card to the relevant Column. Use one Card per deliverable. Add sub-cards for pieces of that deliverable and prerequisites for work that must finish first.

## Choose a workflow category

| Category      | When to use it                                                  |
| ------------- | --------------------------------------------------------------- |
| **Backlog**   | The work is planned for later.                                  |
| **Ready**     | A person or Agent can take it when prerequisites are satisfied. |
| **Active**    | A person or Agent has claimed the current work.                 |
| **Blocked**   | Work is paused for a blocker or decision.                       |
| **Review**    | The deliverable is ready to be reviewed.                        |
| **Done**      | Work is complete.                                               |
| **Cancelled** | Work is no longer needed.                                       |

You can name Columns after your own stages within a category. Moving an Active Card out of its category ends the current work claim. Reopen a Done or Cancelled Card into Backlog before making it Ready again.

## Organize and sequence work

- **Add sub-card** creates a child under the current Card. A child has one parent, which can be on another Board in the Workspace. Each child keeps its own status when you move or complete the parent.
- **Add prerequisite** sets `blocked_by`. For example, require *Verify the figures* on Research before *Publish the report* on Delivery. A prerequisite must be live and **Done** or **Cancelled** to satisfy a dependency. OwlSpace rejects dependencies that would create a cycle, even across Boards.
- Set **Priority** (`none`, `low`, `medium`, `high`, `urgent`) to make triage order visible. Use one **Milestone** for a shared outcome or target date and multiple **Labels** for topics. Milestones and Labels belong to the Workspace, so they can organize Cards across Boards.

## Save a view

Use **Manage views → Create saved view** after choosing filters such as assignee, dependency state, priority, Milestone, or Label. Save a personal view for your own queue (also available to Viewers) or a shared view for the Workspace. Views can use a board or list layout. The default for each Board or Workspace resolves in this order:

1. Your personal default for that location.
2. The shared default for that location.
3. The built-in board view, grouped by Column, with sub-cards collapsed and Done and Cancelled Cards from the last 14 days.

## Archive completed work

Choose how long to keep completed or cancelled Cards on the Board (1 to 3,650 days), or disable automatic archiving for the Workspace. Each Board can inherit, override, or disable the setting. Maintenance archives Done and Cancelled Cards after the configured age unless a live, non-terminal Card still depends on them. Backlog stays available; archiving preserves links and attachments.
