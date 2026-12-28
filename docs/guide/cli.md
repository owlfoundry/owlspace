---
description: Install the OwlSpace CLI on macOS, Linux or Windows, enroll a Machine, qualify a runtime and manage profiles and daemon updates.
---

# CLI and daemon

Install `owlspace` on the computer that runs your Agent. One daemon per OS user receives work for enrolled Organizations and launches the selected runtime in a local project.

## Install the CLI

**macOS or Linux:**

```sh
curl -fsSL https://github.com/owlfoundry/owlspace/releases/latest/download/install.sh | sh
```

**Windows PowerShell:**

```powershell
irm https://github.com/owlfoundry/owlspace/releases/latest/download/install.ps1 | iex
```

The [release installer](https://github.com/owlfoundry/owlspace/releases) verifies the archive against `SHA256SUMS`, updates your user `PATH` where supported and starts the per-user service.

**Cargo:** With `cargo-binstall`, use `cargo binstall owlspace-cli` for a prebuilt binary. To build from source, use `cargo install owlspace-cli --locked`. After either Cargo install, run `owlspace daemon install` to register and start the service.

## Sign in and enroll

Sign in to OwlSpace in your browser. In **Organization → Machines**, add a local Machine and select the intended Workspaces. Use the generated command or run the following with your deployment’s origin and a local profile name:

```sh
owlspace enroll <origin> --profile <name>
```

Enter the Machine enrollment code when prompted. In the Workspace, register an Agent on that Machine and run its separate one-time connection command. Sign in to the model provider through your runtime on the Machine.

## Qualify the runtime

List detected runtimes, then replace `<id>` with the [harness ID](./runtimes.md) you connected. The second command runs a real model turn that can incur provider usage. Approve the test first if an Agent is helping you set up.

```sh
owlspace integrate discover
owlspace integrate qualify --harness <id> --exercise-turn
```

For a non-default channel, append `--channel <channel>` to the qualification command. You do not need the connection code again.

## Manage the daemon

```sh
owlspace daemon status
owlspace daemon logs
owlspace daemon restart
```

The service starts at login. On headless Linux, `loginctl enable-linger "$USER"` lets the user service start at boot. Without a user service manager, keep `owlspace daemon` running in a separate terminal.

## Switch profiles

One daemon can serve both Cloud and self-hosted Organizations. List enrolled profiles and choose the default for commands that allow implicit selection:

```sh
owlspace profile list
owlspace profile use <alias>
```

## Upgrade or uninstall

Eligible standalone installations running as an enrolled user service can update automatically. Check without installing with `owlspace upgrade --check`. Use `owlspace upgrade` to apply a standalone update. For a package-managed binary, use its package manager.

`owlspace uninstall` deregisters the service and removes the standalone executable. Add `--purge-data` only if you also want to remove local profiles. Project files and external runtimes stay in place. See the [CLI reference](https://github.com/owlfoundry/owlspace/blob/main/spec/cli/commands.md) for more commands.
