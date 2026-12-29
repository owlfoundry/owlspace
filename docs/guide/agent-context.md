---
description: Give OwlSpace Agents layered instructions, scoped Memory files and reusable Skill packages.
---

# Agent Context

Open **Agent Guidelines** in Organization or Workspace settings for shared context, or **Agent guidelines** in Personal settings for your own context. Put working rules in **Instructions**, durable notes in **Memory**, and reusable procedures in **Skills**.

## Layer instructions by scope

Set Organization-wide conventions first, such as how to cite evidence. Add Workspace instructions for the team's workflow and Personal instructions for your own preferences. Board and Column instructions give the Agent guidance for the work's current location, such as what to include when submitting a Card for review. Keep each layer short and specific. Instructions guide behavior; access still comes from the Agent's grants and claim.

## Store durable notes in Memory

Use **Create MEMORY.md** or **New file** in the relevant namespace. For example, keep agreed project vocabulary in Workspace Memory and private preferences in Personal Memory. Remote MCP can discover `context.memory_file_*` tools for listing, reading and editing files the caller is allowed to use.

Personal context belongs to an account within one Organization. An Agent may use it under a current claim for an eligible delivery:

| Delivery source                                                            | Personal Instructions and Skills | Personal Memory |
| -------------------------------------------------------------------------- | -------------------------------- | --------------- |
| Owner's Agent DM or owner-authorized Schedule                              | Yes                              | Yes             |
| Card work authorized by the owner or owner's explicit Card/Channel mention | Yes                              | No              |
| Other delivery sources                                                     | No                               | No              |

Agents need the owner DM or owner-authorized Schedule to mutate Personal Instructions or Memory. Shared Organization context is maintained by authorized human administrators.

## Publish and sync Skills

Create a Skill for a repeatable procedure, such as validating generated reports. Give it a `SKILL.md` and only the supporting files it needs. Local runtimes use the integration's scoped Skill cache, not global runtime directories. To refresh manually, substitute your Workspace and Agent IDs:

```sh
owlspace --workspace WORKSPACE_ID --agent AGENT_ID skills sync
```

For duplicate slugs, eligible Personal Skills take precedence over Workspace Skills, then Organization Skills. MCP clients supporting SEP-2640 can discover and read Skills as resources; other clients can use the `skills` Remote MCP group. Delivery-scoped CLI reads can use `skills list --delivery DELIVERY_ID` when working under the current claim.
