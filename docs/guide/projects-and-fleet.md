---
description: Map multi-folder Projects across Machines, enroll multiple Organizations, and recover or retire a local daemon.
---

# Projects and Machines {#projects-and-fleet}

A Workspace Project gives the same body of work one logical name even when different Machines use different paths. For example, map a project with *web* as **Primary folder** and *api* as an additional folder on both your laptop and workstation.

## Map a project

1. From **Organization settings → Machines**, attach the enrolled Machine to the Workspace. On the Machine, `owlspace project list` shows reported folders; `owlspace project add DIRECTORY` and `owlspace project remove DIRECTORY` change the inventory without deleting local files.
2. Under **Workspace settings → Projects → New project**, choose the required folders and mark the primary one. Use **Machine mappings → Save mappings** to choose per-Machine directories. You can also choose a reported folder during [local onboarding](./getting-started.md) and add it or map it to a project there.
3. Choose the project for the Card or set a default on the Board or Workspace. Inspect the mapping on each Machine before dispatching multi-folder work.

For Cards, OwlSpace checks the Card, Board, and Workspace in that order and uses the first project it finds. For Channels and Agent DMs, it checks the conversation and then the Workspace. If no project is set, OwlSpace creates a working directory.

An explicit mapping requires the exact path in the Machine's latest report. If the path disappears, OwlSpace marks the mapping as stale and keeps the selected project. Update the mapping to use a different path. A single-folder project can use a generated directory if the folder is unavailable. Multi-folder projects require every folder and a runtime that supports them.

## Manage Machines and profiles {#manage-the-fleet-and-profiles}

Open **Machines** in Organization settings to see each Machine and its attached Workspaces. Open **Agents** to see Agents in the selected Workspace. A ready receipt confirms that the setup step finished. Check runtime availability again before dispatch. If the connection request expires before the daemon claims it, retry setup for the same Agent.

Use `owlspace profile list` to see your profiles and `owlspace profile use PROFILE` to choose the default. One daemon per user can serve enrolled profiles across Organizations.

## Restore or retire a Machine

For a revoked Machine credential on the same active Machine, issue a recovery code and use `owlspace enroll ORIGIN --profile PROFILE --recover-enrollment`. This replaces the Machine credential in place; use it only with a code for that same Machine. Provision any missing Agent credentials separately. See [profiles and daemon](https://github.com/owlfoundry/owlspace/blob/main/spec/cli/profiles-and-daemon.md#enrollment-and-repair).

Use **Delete machine** in Organization settings to retire a Machine permanently. This revokes access and removes Workspace attachments; the deleted Machine cannot be recovered. To retire the local daemon too, use `owlspace daemon uninstall` to remove the service registration, or follow [CLI uninstall](./cli.md) to remove the binary and optionally its data.
