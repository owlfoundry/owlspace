---
description: Choose workspace folders for each local Agent, sync folder selections, and manage enrolled Machines and profiles.
---

# Agent folders and Machines {#projects-and-fleet}

Workspace folders tell a local Agent where to run. Each Agent has its own selection on its Machine, used for Cards, Channels, Agent DMs, and automation.

## Choose an Agent’s workspace folders

1. Attach the Machine to your Workspace under **Organization settings → Machines**. As the Machine owner, choose folders while [connecting the Agent](./getting-started.md) or open its **Workspace folders** settings later.
2. Pick a folder from the Machine’s inventory, or add all roots from a suggested group if the runtime supports multiple folders. On the Machine, `owlspace folder list` lists the current discoveries. `owlspace folder add DIRECTORY` and `owlspace folder remove DIRECTORY` manage manual entries without deleting local files.
3. Save to apply the selection to new work. Running turns keep their existing folders. To reuse a saved selection, choose **Sync folders to other Agents** and select the folders and compatible Agents on this Machine in the same Workspace. Sync replaces the selected targets’ choices without copying files or linking future edits.

With no folders selected, the Agent runs in its private built-in work folder, also called a greenfield folder. One selection makes that directory the working directory. With multiple selections, the Agent starts in its built-in work folder and the runtime opens all selected folders as additional directories. The built-in folder retains its contents when you change the selection.

Only the Machine owner can see its paths. A missing selection stays marked as unavailable until you refresh the inventory, reselect a folder, or remove it. If a selected folder cannot be opened, the Agent rejects that work; fix its selection before retrying.

## Manage Machines and profiles {#manage-the-fleet-and-profiles}

Open **Machines** in Organization settings to see each Machine and its attached Workspaces. Open **Agents** to see Agents in the selected Workspace. A ready receipt confirms that the setup step finished. Check runtime availability again before dispatch. If the connection request expires before the daemon claims it, retry setup for the same Agent.

Use `owlspace profile list` to see your profiles and `owlspace profile use PROFILE` to choose the default. One daemon per user can serve enrolled profiles across Organizations.

## Restore or retire a Machine

For a revoked Machine credential on the same active Machine, issue a recovery code and use `owlspace enroll ORIGIN --profile PROFILE --recover-enrollment`. This replaces the Machine credential in place; use it only with a code for that same Machine. Provision any missing Agent credentials separately. See [profiles and daemon](https://github.com/owlfoundry/owlspace/blob/main/spec/cli/profiles-and-daemon.md#enrollment-and-repair).

Use **Delete machine** in Organization settings to retire a Machine permanently. This revokes access and removes Workspace attachments; the deleted Machine cannot be recovered. To retire the local daemon too, use `owlspace daemon uninstall` to remove the service registration, or follow [CLI uninstall](./cli.md) to remove the binary and optionally its data.
