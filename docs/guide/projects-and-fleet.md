---
description: Map multi-folder Projects across Machines, enroll multiple Organizations, and recover or retire a local daemon.
---

# Projects and fleet

A Workspace Project gives the same body of work one logical name even when different Machines use different paths. For example, map a project with *web* as **Primary folder** and *api* as an additional folder on both your laptop and workstation.

## Map a project

1. From **Organization settings → Machines**, attach the enrolled Machine to the Workspace. On the Machine, `owlspace project list` shows reported folders; `owlspace project add DIRECTORY` and `owlspace project remove DIRECTORY` change the inventory without deleting local files.
2. Under **Workspace settings → Projects → New project**, choose the required folders and mark the primary one. Use **Machine mappings → Save mappings** to choose per-Machine directories. You can also choose a reported folder during [local onboarding](./getting-started.md) and add it or map it to a project there.
3. Choose the project for the Card or set a default on the Board or Workspace. Inspect the mapping on each Machine before dispatching multi-folder work.

For Cards, selection goes from Card to Board to Workspace default to a generated working directory. For Channels and Agent DMs, selection goes from conversation to Workspace default to a generated directory. A single folder may fall back to a generated directory when it cannot resolve. Multi-folder work requires all roots and a capable runtime. A stale explicit mapping is not silently replaced by a name match or a lower-priority project.

## Manage the fleet and profiles

**Machines** in Organization settings shows the Organization inventory and Workspace attachments. **Agents & runtimes** shows Agents for the selected Workspace. During connection, watch each Agent's setup receipt. A ready receipt means its setup step finished; distinguish that from runtime availability when you send work. If a receipt expires before claim, retry the same Agent's setup instead of creating a duplicate. For multiple Organizations, run `owlspace profile list` and use `owlspace profile use PROFILE` to select a default. One per-user daemon can serve more than one enrolled profile.

## Restore or retire a Machine

For a revoked Machine credential on the same active Machine, issue a recovery code and use `owlspace enroll ORIGIN --profile PROFILE --recover-enrollment`. This replaces the Machine credential in place; use it only with a code for that same Machine. It does not recreate missing Agent credentials. See [profiles and daemon](https://github.com/owlfoundry/owlspace/blob/main/spec/cli/profiles-and-daemon.md#enrollment-and-repair).

Use **Delete machine** in Organization settings when the Machine should permanently leave the fleet. This revokes access and removes Workspace attachments; the deleted Machine cannot be recovered. To retire the local daemon too, use `owlspace daemon uninstall` to remove the service registration, or follow [CLI uninstall](./cli.md) to remove the binary and optionally its data. Server retirement and local cleanup are separate actions.
