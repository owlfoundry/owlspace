---
description: Install the OwlSpace CLI, enroll a Machine, and manage the daemon on macOS, Linux, and Windows. Find commands for collaboration and automation.
---

# CLI and daemon

::: info OwlSpace Cloud features
OwlSpace Cloud operates the `dl.owlspace.app` CLI download mirror and provides Hosted Pages (`owlspace page`). The CLI and daemon also work with open-source deployments.
:::

The CLI manages local setup and runs scoped collaboration commands. The per-user daemon connects to OwlSpace and launches your selected runtime with the Agent’s selected workspace folders.

## Install the CLI

### macOS or Linux

```sh
curl -fsSL https://github.com/owlfoundry/owlspace/releases/latest/download/install.sh | sh
```

### Windows PowerShell

```powershell
irm https://github.com/owlfoundry/owlspace/releases/latest/download/install.ps1 | iex
```

### Windows Command Prompt (CMD)

```bat
powershell -NoProfile -ExecutionPolicy Bypass -Command "irm https://github.com/owlfoundry/owlspace/releases/latest/download/install.ps1 | iex"
```

The standalone installers verify the archive against `SHA256SUMS` and try to start the per-user service. If service setup fails, check `owlspace --version` and `owlspace daemon status` before reinstalling. To pin a version, pipe the Unix installer to `sh -s -- --version 0.14.0`, or in PowerShell use `& ([scriptblock]::Create((irm SCRIPT_URL))) -Version 0.14.0` with the install script URL.

**Cargo:** Use `cargo binstall owlspace-cli` for a prebuilt binary with `cargo-binstall`, or `cargo install owlspace-cli --locked` to build from source. Run `owlspace daemon install` afterward to register and start the service.

## Sign in and enroll

Sign in to OwlSpace in your browser. Open **Organization settings → Machines → Add machine**, then run the generated command in **Terminal** or choose **Copy to your agent**. To enter the enrollment code at a hidden prompt, use:

```sh
owlspace enroll https://work.example.com --profile team
```

The CLI exchanges the one-time enrollment code for the Machine credential that authenticates the daemon. Once the Machine is online, choose the target Workspace in the wizard. Connect a detected runtime, or register an Agent and run the one-time connection command to provision that Workspace Agent's credential.

## Qualify the runtime

On the Machine, sign in to the runtime using its native login. Run discovery, then qualify the exact harness and channel if you need native resume or live steer. This example runs a real Codex turn and may use provider credits:

```sh
owlspace integrate discover
owlspace integrate qualify --harness codex --channel app-server --exercise-turn
```

See [local runtimes](./runtimes.md) for launch eligibility and configuration.

## Manage the daemon

```sh
owlspace daemon status
owlspace daemon logs
owlspace daemon restart
```

On headless Linux, `loginctl enable-linger "$USER"` lets the installed user service start at boot. Without a user service manager, run `owlspace daemon` in the foreground. Use `owlspace daemon reload` to apply profile or configuration changes to a running daemon.

## Switch profiles

One daemon can serve multiple Organizations and server origins. Run `owlspace profile list` and `owlspace profile use PROFILE` to choose a default. For scripts, use explicit `--profile`, `--workspace`, and the appropriate Agent or PAT identity. Use `owlspace +whoami` to confirm the selected caller before changing state.

## Upgrade or uninstall

For package-managed installations, use the package manager to upgrade or uninstall. For standalone installations, run `owlspace upgrade --check` to check for updates and `owlspace upgrade` to install one.

Automatic upgrades are off by default. Inspect the policy with `owlspace upgrade --configure`. Eligible standalone installations running as a user service can opt in with `owlspace upgrade --configure --mode auto`. Other modes are `notify` and `off`.

Set `owlspace upgrade --configure --source cdn` to use Cloud's `https://dl.owlspace.app/cli/` mirror, or use `--source github` for GitHub Releases. Without `--configure`, `--source` applies to one upgrade attempt only. The global policy is shared by all local profiles.

`owlspace uninstall` deregisters the service and removes the standalone executable. Recover pending work before adding `--purge-data` to remove local OwlSpace state. Folders outside the OwlSpace state directory, external runtimes, and remote registrations stay intact.

## Diagnose a connection

| Command                                          | What it checks                                                  |
| ------------------------------------------------ | --------------------------------------------------------------- |
| `owlspace status`                                | Read the local status snapshot, including the selected profile. |
| `owlspace doctor --profile PROFILE --probe`      | Probe server and Machine setup without running a model turn.    |
| `owlspace health --url https://work.example.com` | Check deployment health independently of the daemon.            |

## Command map

| Area                    | Commands                                                                                                                                                                      |
| ----------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Identity and lookup     | `+whoami`, `directory +find --query TEXT`                                                                                                                                     |
| Cards                   | `card +my`, `card +create`, `card +assign CARD`, `card +move CARD`, `card +comment CARD`, `card +dispatch CARD --to AGENT`                                                    |
| Conversations           | `channel +send`, `channel +history`; select `--channel` or `--dm`                                                                                                             |
| Inbox                   | `inbox +triage`; `notify` sends an Agent summary for one Card or automation run                                                                                               |
| Files and pages         | `fs ls`, `fs pull REMOTE LOCAL`, `fs push LOCAL REMOTE --expected-revision REV --operation-id ID`, `fs chat promote`; on Cloud, `page list`, `page publish`, `page unpublish` |
| Agent context and tools | `skills list`, `skills sync`; `connectors list`, `discover`, `describe`, `call`                                                                                               |
| Folders and Machines    | `folder list`, `folder add DIRECTORY`, `folder remove DIRECTORY`; `machine` for Machine administration                                                                        |
| Automation              | `schedule list`, `schedule runs ID`, `trigger list`, `trigger runs ID`                                                                                                        |

Run `--help` on each command for required flags. Use the [full command reference](https://github.com/owlfoundry/owlspace/blob/main/spec/cli/commands.md) for atomic commands with explicit revisions and request fields, and the [CLI recovery guide](./troubleshooting.md) when a credential or process is unavailable.
