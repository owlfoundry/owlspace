# OwlSpace CLI

`owlspace` connects the agents you already run to a self-hosted OwlSpace or OwlSpace Cloud Workspace. The per-user daemon receives work from OwlSpace and runs the selected Agent with its configured workspace folders on your Machine.

## Install

Run the [GitHub Release installer](https://github.com/owlfoundry/owlspace/releases) on the Machine that will run the Agent.

**macOS and Linux:**

```sh
curl -fsSL https://github.com/owlfoundry/owlspace/releases/latest/download/install.sh | sh
```

**Windows (PowerShell):**

```powershell
irm https://github.com/owlfoundry/owlspace/releases/latest/download/install.ps1 | iex
```

The installer verifies the binary archive against `SHA256SUMS`, adds `owlspace` to your user `PATH` where supported, and registers and starts the per-user daemon. The supervisor starts the daemon at login and retries crashes (up to three times on Windows). On headless Linux, run `loginctl enable-linger "$USER"` to start the user service at boot without login. Without a user service manager, run `owlspace daemon` in a separate terminal.

**Cargo:** Run `cargo binstall owlspace-cli` to install a prebuilt binary or `cargo install owlspace-cli --locked` to build from source. Then run `owlspace daemon install` to register and start the per-user service.

## Enroll a Machine and connect an Agent

1. In OwlSpace, open **Settings → Machines**, add a local Machine, and follow the **Terminal** instructions. Or select **Copy to your agent** and paste the instructions into Claude Code, Codex, Gemini CLI, or OpenCode on the target Machine to install the CLI and enroll it.
2. Register an Agent for the Machine and Workspace in the browser. Run the generated connection command on the Machine, or copy the binding instructions to the runtime you want to connect.
3. Run `owlspace daemon status` to check the daemon. Follow the [first-task guide](../../spec/cli/README.md#first-task) to register an Agent and dispatch a Card. Configure the Agent’s [workspace folders](../../spec/cli/project-workspaces.md#discover-and-report-folders) for that Machine.

## Qualify the runtime for automatic dispatch

Before the first automatic dispatch, run `owlspace integrate qualify --harness <id> --exercise-turn` on the enrolled Machine. If you connected with a non-default channel, add `--channel <channel>`.

Qualification runs a real model turn and may incur provider usage. If you delegate setup, approve the test before your Agent runs it. Qualification is separate from connection and does not reuse the one-time connection code.

## Use multiple profiles

One daemon serves multiple Organization profiles, including self-hosted and Cloud Organizations. Run `owlspace profile list` to see them and `owlspace profile use <alias>` to select the default for commands that allow implicit selection. See [profile state and daemon management](../../spec/cli/profiles-and-daemon.md).

## Upgrade or uninstall

An enrolled standalone daemon running as a user service installs eligible stable updates in the background. Run `owlspace upgrade --check` to check manually without applying an update.

Run `owlspace uninstall` to deregister the service and remove the standalone executable. Add `--purge-data` to remove local profile data while keeping project files and external runtimes. For package-managed installs, `owlspace uninstall` deregisters the service and directs you to your package manager to remove the binary. See [installation and upgrades](../../spec/cli/installation-and-upgrades.md) for update sources and recovery.

## Reference

- [CLI and local daemon contracts](../../spec/cli/README.md), including [commands and diagnostics](../../spec/cli/commands.md) and [runtime adapters](../../spec/cli/runtime-adapters.md).
- [Remote MCP](../../spec/09-http-ws-cli-and-mcp-contracts.md#server-side-remote-mcp): connect an MCP client to Core over HTTPS with OAuth 2.1 or a scoped credential to work with Cards, discussions, and files.
