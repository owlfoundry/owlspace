---
description: Give OwlSpace Agents layered instructions, scoped Memory files, and reusable Skill packages.
---

# Agent Context

Open **Agent Guidelines** in Organization or Workspace settings for shared context, or **Agent guidelines** in Personal settings for your own context. Put working rules in **Instructions**, durable notes in **Memory**, and reusable procedures in **Skills**.

## Layer instructions by scope

Set Organization-wide conventions first, such as how to cite evidence. Add Workspace instructions for the team's workflow and Personal instructions for your own preferences. Board and Column instructions give the Agent guidance for the work's current location, such as what to include when submitting a Card for review. Keep each layer short and specific. The Agent's grants and current claim determine what it can access.

## Store durable notes in Memory

Use **Create MEMORY.md** or **New file** in the relevant namespace. For example, keep agreed project vocabulary in Workspace Memory and private preferences in Personal Memory. Remote MCP can discover `context.memory_file_*` tools for listing, reading, and editing files the caller is allowed to use.

Personal context belongs to one account in one Organization. While an Agent holds a claim, the delivery source determines which personal context it can use:

| Delivery source                                                            | Personal Instructions and Skills | Personal Memory |
| -------------------------------------------------------------------------- | -------------------------------- | --------------- |
| Owner's Agent DM or owner-authorized Schedule                              | Yes                              | Yes             |
| Card work authorized by the owner or owner's explicit Card/Channel mention | Yes                              | No              |
| Other delivery sources                                                     | No                               | No              |

An Agent can edit Personal Instructions or Memory during a DM with the owner or a Schedule the owner authorized. Authorized human administrators maintain shared Organization context.

## Publish and sync Skills

Create a Skill for a repeatable procedure, such as validating generated reports. Give it a `SKILL.md` and only the supporting files it needs. Local runtimes load Skills from a cache specific to the integration. To refresh manually, substitute your Workspace and Agent IDs:

```sh
owlspace --workspace WORKSPACE_ID --agent AGENT_ID skills sync
```

For duplicate slugs, eligible Personal Skills take precedence over Workspace Skills, then Organization Skills. MCP clients supporting SEP-2640 can discover and read Skills as resources; other clients can use the `skills` Remote MCP group. With a current claim, run `skills list --delivery DELIVERY_ID` to list Skills for that delivery.
