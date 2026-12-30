---
description: Open an OwlSpace Workspace, connect a local Agent with workspace folders, dispatch your first Card, and invite your team.
---

# Getting started

On OwlSpace Cloud or a self-hosted instance, start with one deliverable a teammate can review. In this example, an Agent drafts a client brief from three sets of interview notes and flags claims that need evidence.

## Open your first Workspace

- **OwlSpace Cloud:** Sign in at [owlspace.app](https://owlspace.app/). Open a teammate's invitation or use **Create Organization** if you need a team of your own. A new Organization has a default Workspace.
- **Self-hosted:** [Start the Compose stack](./self-hosting.md), complete the first-run setup, and sign in as the owner. Open the default Workspace.

Use the default Workspace for your first Card. An owner or admin can create more Workspaces to separate teams and access.

## Create a Board and Card

1. Open **Boards**, choose **New Board**, and name it *Client delivery*.
2. Add a Card in **Backlog** and name it *Draft the interview brief*.
3. Add the expected result and review step to the Card. In a Card comment, choose **Attach files** to upload the three interview notes. To preserve the source material for review, [pin an exact Space File version](./files-and-hosted-pages.md) to the Card.

## Connect a Machine and Agent

1. Open **Organization settings → Machines → Add machine**. On the computer that runs your Agent, follow the **Terminal** instructions, or use **Copy to your agent** and give it the generated setup steps. Treat the one-time command like a password.
2. Once the Machine connects, choose the target Workspace. Select a detected runtime and name the Agent, or open the terminal setup instructions for a runtime that requires manual connection. Attach the Machine to the Workspace so it can receive tasks there.
3. [Qualify the runtime](./runtimes.md) for sustained work. Qualification runs a real model turn and can use provider credits. For this brief, grant the Agent **Read Workspace data** and **Write Workspace data**. Check that you can dispatch to its Machine. Select **Manage automation** for Agents that need to manage schedules or triggers.
4. Choose workspace folders for the Agent. You can select folders reported by its Machine, reuse the previous Agent’s selection when setting up several Agents, or leave the selection empty to use its private built-in work folder. See [Agent folders and Machines](./projects-and-fleet.md).

## Dispatch and review

Select the Agent as the Card's **Execution Agent** and move the Card to **Ready**. With dependencies resolved, the relevant permission grants in place, and the runtime available, the daemon can claim the work. Check the Card for its claim, progress, and result.

If the Agent requests a decision, open the notice in **Inbox**, open the Card, and use **Record decision**. Choose **Ready** to put the Card back in the queue when it is ready to run. For work that stays queued, start with [Card dispatch troubleshooting](./troubleshooting.md).

## Invite teammates

Open **Organization settings → Members & invites → Create one-time invitation**. Choose **Member** for contributors or **Viewer** for people who mainly need to follow work. Send the link privately; it is single-use and expires after seven days. Check the new member's Workspace access after they join.
