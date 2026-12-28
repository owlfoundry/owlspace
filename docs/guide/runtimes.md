---
description: Connect Claude Code, Codex, Gemini CLI, OpenCode and supported ACP runtimes to OwlSpace across multiple machines.
---

# Connect existing runtimes

OwlSpace sends work to the runtime you already use. For example, one Agent can summarize interviews on a laptop while another checks figures on a workstation. Both can report to Cards in the same Workspace.

## Choose a runtime

Install and sign in to the runtime under the OS account that runs the daemon. Run `owlspace integrate discover` on that Machine to see which entry points are available.

| Runtime                                                 | Harness ID | Default channel   |
| ------------------------------------------------------- | ---------- | ----------------- |
| [Claude Code](https://owlspace.app/agents/claude-code/) | `claude`   | `headless-stream` |
| [Codex](https://owlspace.app/agents/codex/)             | `codex`    | `app-server`      |
| [Gemini CLI](https://owlspace.app/agents/gemini-cli/)   | `gemini`   | `acp`             |
| [OpenCode](https://owlspace.app/agents/opencode/)       | `opencode` | `acp`             |

See how [Claude Code, Codex and Gemini CLI hand off work across machines](https://owlspace.app/claude-code-codex-gemini/) using Card dependencies and pinned file versions.

For other Agent Client Protocol (ACP) runtimes, check the local discovery results for a supported adapter and channel. The daemon needs a launch configuration for the specific runtime. See [runtime adapters](https://github.com/owlfoundry/owlspace/blob/main/spec/cli/runtime-adapters.md) for the integration contract.

## Connect and qualify

1. [Install the CLI and enroll the Machine](./cli.md). Attach it to the intended Workspace.

2. Register the Agent in that Workspace. On its Machine, use the connection instructions for the chosen runtime.

3. Qualify that exact channel before automatic work. For example, the following Codex test runs a model turn and may incur provider usage:

   ```sh
   owlspace integrate qualify --harness codex --exercise-turn
   ```

4. Select a project for the Card. In **Workspace settings → Projects**, verify that its folders map to the intended directories on this Machine.

Repeat the procedure on each Machine. Share inputs through Space Files when the other computer cannot access a local folder.

## Diagnose a stalled Card

Check `owlspace daemon status` on the target Machine. To check server health, capabilities and Machine bindings without launching a model turn, supply your profile name:

```sh
owlspace doctor --profile <name> --probe
```

On the Board, verify the selected Execution Agent, the project mapping and [dispatch permissions](./security.md).
