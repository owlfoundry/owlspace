---
description: Connect Claude Code, Codex, Gemini CLI, OpenCode, and ACP agents to OwlSpace; verify runtime capabilities and manage local accounts.
---

# Connect existing runtimes

Install and sign in to the runtime under the same OS account that runs the OwlSpace daemon. On each Machine, `owlspace integrate discover` reports installed entry points and available channels without running a model turn.

## Choose a runtime

| Runtime     | Harness ID and channel                   | Native thread and live updates                                       |
| ----------- | ---------------------------------------- | -------------------------------------------------------------------- |
| Claude Code | `claude` / `headless-stream`             | Native stream sessions; verify resume and live steer locally         |
| Codex       | `codex` / `app-server`                   | Native app-server threads; verify resume and live steer locally      |
| Gemini CLI  | `gemini` / `acp`                         | ACP sessions; verify the capabilities of the installed version       |
| OpenCode    | `opencode` / `acp`                       | ACP sessions; verify the capabilities of the installed version       |
| Other ACP   | Harness ID and ACP launch from discovery | Depends on the supported adapter and negotiated session capabilities |

Claude Code also has an `interactive-pty` route for eligible local logins; qualify it before using it for unattended work. For a custom runtime, see the [adapter and launch playbooks](https://github.com/owlfoundry/owlspace/blob/main/spec/cli/harness-playbooks.md). To use a provider-hosted execution service, see [Cloud runtimes](./cloud-agents.md).

## Connect and qualify

1. [Enroll and attach the Machine](./cli.md). In the Workspace, use **Add Agent**, then **Connect automatically** if the Machine offers it, or **Connect in terminal** to run the generated `owlspace integrate connect` command. Treat the one-time connection code as a credential. `--dry-run` previews the selection without provisioning.

2. Verify the exact channel if you want native resume or live steering. For example, on the Codex Machine, run:

   ```sh
   owlspace integrate qualify --harness codex --channel app-server --exercise-turn
   ```

3. Check the Agent’s workspace folders before dispatching. Claude `interactive-pty` accepts one selected folder; Claude `headless-stream` and Codex can use several. For other runtimes, check the limit shown in the folder editor. After updating the local runtime, recheck qualification and run `owlspace integrate sync` for that integration to refresh the unmodified files it still manages.

`--exercise-turn` runs a real, time-limited model turn in a temporary directory and may use provider credits. To inspect saved results without calling the model, run `qualify` without `--exercise-turn`.

A supported structured channel can start a first turn before the trial if the daemon manages the runtime and recognizes the installed build. Later inputs queue until a matching trial confirms resume or live steering. PTY requires a successful trial before the first turn.

## Set runtime configuration and accounts

Configure portable settings such as harness, channel, model, and effort in the Agent's runtime settings. Explicit local overrides win, followed by the Workspace's desired Agent settings and local detection. Keep executable paths, arguments, and credentials on the Machine.

Use runtime account slots when a supported adapter needs an explicit native account or provider route. The adapter checks the selected identity before launching; an incompatible or unverifiable slot blocks work. The usage display shows the latest runtime data you can access. Accounts stay configured during gaps in reporting. For supported combinations, see [runtime account support](https://github.com/owlfoundry/owlspace/blob/main/spec/cli/harness-playbooks.md#runtime-account-support).

## Diagnose a stalled Card

Run `owlspace daemon status` and `owlspace doctor --profile PROFILE --probe` on the target Machine. Check the Agent, runtime, [workspace folders](./projects-and-fleet.md), and sender's dispatch grant. See [troubleshooting](./troubleshooting.md) for the dispatch checklist.
