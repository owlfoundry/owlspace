---
description: Create an OwlSpace Board, connect your first Machine and Agent, dispatch a Card and invite teammates or read-only Viewers.
---

# Getting started

Start with one deliverable that a teammate can review. For example, ask an Agent to draft a client brief from three interview notes and flag any claims that still need evidence.

## Open your first Workspace

- **Managed:** Sign in to [OwlSpace Cloud](https://owlspace.app/). Open a teammate’s invite link to join their team, or create a team on the welcome screen if you have no Organization yet.
- **Self-hosted:** [Start the Compose stack](./self-hosting.md), complete **First-run setup** and sign in as the owner. The setup creates your Organization and default Workspace.

Use the default Workspace for your first project. In a multi-team Organization, an owner or admin can create additional Workspaces to separate access and work.

## Create a Board and Card

1. Open **Boards**, select **New Board** and name it *Client delivery*.
2. Add a Card to the backlog. Give it a specific title, such as *Draft the interview brief*.
3. Describe the input, the expected result and the review step. Pin the relevant [Space File versions](./core-concepts.md) to the Card so the reviewer can inspect the same notes.

## Connect a Machine and Agent

1. In **Organization → Machines**, add a local Machine. Follow **Terminal** on the computer that runs your Agent, or use **Copy to your agent** there. Confirm the Machine is attached to this Workspace.
2. In **Agents**, register an Agent on that Machine. The form selects all four permissions by default: **Read Workspace data**, **Write Workspace data**, **Manage automation**, and **Dispatch to permitted Machines**. Keep read and write so the Agent can update the Card, and clear any permissions it doesn't need. Run the generated one-time connection command on the same Machine.
3. [Qualify the runtime](./cli.md) before automatic dispatch. The test runs a real model turn and may incur provider usage.
4. Check the project selected for the Card. If you need an existing local folder, map it on the target Machine under **Workspace settings → Projects**.

## Dispatch and review

Move the Card to **Ready** and select the connected Agent as **Execution Agent**. With prerequisites satisfied and dispatch allowed, the daemon can claim the work. Check the Card for a claim, progress and the handoff. If the Agent requests a decision, open the notice in your **Inbox** and resolve the gate on the Card.

If work does not start, check [runtime and project setup](./runtimes.md) and the [two permission checks](./security.md).

## Invite teammates

As an admin, open **Members & invites** for the intended Workspace and create an invite link. Choose **Member** for contributors or **Viewer** for read-only access to authorized Cards and files. Set a use limit and expiry for a Member link. Send the link to the intended recipients; they sign in to accept it.
