---
description: Connect Claude Code, Codex, Gemini CLI, OpenCode and ACP agents to OwlSpace; verify runtime capabilities and manage local accounts.
---

# Connect existing runtimes

Install and sign in to the runtime under the same OS account that runs the OwlSpace daemon. On each Machine, `owlspace integrate discover` reports installed entry points and available channels without running a model turn.

## Choose a runtime

| Runtime     | Harness and channel                      | Native thread and live updates                                       |
| ----------- | ---------------------------------------- | -------------------------------------------------------------------- |
| Claude Code | `claude` / `headless-stream`             | Native stream sessions; verify resume and live steer locally         |
| Codex       | `codex` / `app-server`                   | Native app-server threads; verify resume and live steer locally      |
| Gemini CLI  | `gemini` / `acp`                         | ACP sessions; verify the capabilities of the installed version       |
| OpenCode    | `opencode` / `acp`                       | ACP sessions; verify the capabilities of the installed version       |
| Other ACP   | Harness ID and ACP launch from discovery | Depends on the supported adapter and negotiated session capabilities |

Claude Code also has an `interactive-pty` route for eligible local logins; qualify it before using it for unattended work. For a custom runtime see the [adapter and launch playbooks](https://github.com/owlfoundry/owlspace/blob/main/spec/cli/harness-playbooks.md). To use a provider-hosted execution service, see [Cloud runtimes](./cloud-agents.md).

## Connect and qualify

1. [Enroll and attach the Machine](./cli.md). In the Workspace, use **Add Agent**, then **Connect automatically** if the Machine offers it, or **Connect in terminal** to run the generated `owlspace integrate connect` command. Treat the one-time connection code as a credential. `--dry-run` previews the selection without provisioning.

2. Verify the exact channel if you want native resume or live steering. For example, on the Codex Machine run:

   ```sh
   owlspace integrate qualify --harness codex --channel app-server --exercise-turn
   ```

3. Check the project's mapped directories before dispatching. After updating the local runtime, recheck qualification and run `owlspace integrate sync` in the scoped integration to refresh still-owned, unmodified setup assets.

The exercise runs a real, bounded model turn in a temporary directory and may incur provider usage. Supported structured channels can start a first turn without saved trial evidence when the daemon owns their lifecycle and recognizes the installed build. They queue later inputs instead of resuming or steering until matching evidence is available. PTY requires a successful trial. Check `qualify` without `--exercise-turn` to inspect saved evidence without a model call.

## Set runtime configuration and accounts

Configure portable settings such as harness, channel, model and effort in the Agent's runtime settings. Explicit local overrides win, followed by the Workspace's desired Agent settings and local detection. Keep executable paths, arguments and credentials on the Machine.

Use runtime account slots when a supported adapter needs an explicit native account or provider route. The adapter checks the selected identity before launching; an incompatible or unverifiable slot blocks work. Usage displays the latest permitted observation from the runtime; unavailable observations do not remove an account. For supported combinations see [runtime account support](https://github.com/owlfoundry/owlspace/blob/main/spec/cli/harness-playbooks.md#runtime-account-support).

## Diagnose a stalled Card

Run `owlspace daemon status` and `owlspace doctor --profile PROFILE --probe` on the target Machine. Check the Agent, runtime, [project mapping](./projects-and-fleet.md) and sender's dispatch grant. See [troubleshooting](./troubleshooting.md) for the dispatch checklist.
