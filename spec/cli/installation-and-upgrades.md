# Installation and upgrades

Install one `owlspace` binary verified by SHA-256 from GitHub Releases and optionally run it as a per-user service. Upgrades replace that binary after draining work and migrate local state forward; profiles, project files, and the receipt ledger stay in place.

| Action  | What success means                                                                     |
| ------- | -------------------------------------------------------------------------------------- |
| Install | The verified binary runs; report user service and shell resolution separately.         |
| Upgrade | The SHA-256 verified candidate runs with compatible IPC and migrated local state.      |
| Remove  | The requested OwlSpace component is removed; local files and external runtimes remain. |

## Installation and verification

Standalone installers (`install.sh` for macOS/Linux and `install.ps1` for Windows) download the target release archive from GitHub Releases and verify its SHA-256 digest against `SHA256SUMS` (or `release-manifest.json`) before writing the binary. Re-running installation repairs owned installation pieces without replacing profiles or taking ownership of a package-manager install. Detect PATH shadowing and report the installed path and the executable the shell actually resolves.

Standalone installation registers and starts the [per-user service](profiles-and-daemon.md#daemon-and-local-control) by default without credentials; `--no-daemon` skips registration. On partial success, report a usable binary separately from service failure and give a retry or foreground command. Avoid writing broad service or credential permissions to make a headless environment appear ready.

## Drain and service control

Stopping, updating, or removing OwlSpace never terminates or uninstalls an attached shared server or desktop app. Manual stop, restart, and replacement first close admission to new deliveries and preserve existing durable receipts. Allow running work to settle and resolve ambiguous transitions within a bounded wait. Preserve already accepted pending receipts for recovery; never start new work to empty the queue. An active invocation crosses a daemon restart only if the adapter can prove continuity and reattach without replay or loss of fence. Continue lease management and terminal reporting while draining.

If the bounded drain times out, report remaining invocations and leave the daemon running unless the operator used `daemon stop --force`. Resume admission on the still-running daemon after a deferred stop, restart, or upgrade. `upgrade --force` does not bypass the drain. Explicit force stops the local daemon without waiting for active invocations to settle. Preserve receipts for recovery and report unverified external stop as unknown. Stop completes when the supervisor and IPC confirm the service is down; restart completes when compatible IPC is ready again.

## Self-upgrade and migrations

Standalone daemons support update checks and SHA-256 verified binary upgrades from GitHub Releases (`upgrade.mode = "auto" | "notify" | "off"`, checking roughly every six hours with jitter). `notify` reports available updates without modifying the binary; `off` disables background checks; `upgrade --check` reports available updates without applying them. Automatic upgrades require a strictly newer stable version on a standalone install. Replacing a package-manager installation requires explicit manual `--force`. The upgrader fetches public GitHub Release artifacts (`release-manifest.json`, `SHA256SUMS`, and the target archive) without sending deployment, profile, credential, or usage data.

Serialize replacement. Stage the candidate on the installation volume, verify its SHA-256 digest against the [GitHub Release manifest and `SHA256SUMS`](../10-pwa-ui-operations-and-tech-stack.md#cli-release-and-cross-platform-ci), and run candidate `--version` and `self-check` before draining and replacing the executable atomically on the same volume. A verification or drain failure leaves the existing binary untouched and usable.

Maintain forward-compatible schema and configuration migrations across upgrades: local CLI configuration, profiles, and the receipt/ledger database carry explicit schema versions and migrate forward cleanly on startup without losing profiles, credentials, or unresolved receipts. When restarting the service after replacement, verify compatible IPC, readable profiles and credentials, and ledger access; remote outage alone does not fail local verification. Without a service, verify the binary and local state without registering one.

## Removal

| Operation             | Completion boundary                                                                                                                                                                   |
| --------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Integration uninstall | Remove still-owned, unmodified OwlSpace Skill files tracked in the drift manifest. Leave user edits and external configuration untouched.                                             |
| Profile remove        | Drain that profile, close carriers, stop admission, and remove active local configuration and its credential references. Report any unresolved work and remote revocation separately. |
| Daemon uninstall      | Drain and deregister the user service; keep binary, profiles, and user data.                                                                                                          |
| Binary uninstall      | Deregister the standalone service and remove owned executable installation files. Delegate package-managed removal to its manager.                                                    |

Local teardown preserves local artifacts, user edits, [project directories](project-workspaces.md), and recoverable records unless the user explicitly requests data deletion. Report unresolved invocations separately from cleanup. Remove active profile secrets only when reconciliation can proceed without them; otherwise leave removal pending. Removal does not certify that a native invocation stopped. Show affected profiles and the PWA route for server revocation. Offline completion says **Removed locally; server revocation unverified**. Neither removing local credentials nor deleting a service revokes a server registration or an Agent identity used elsewhere.
