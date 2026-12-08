# Installation and upgrades

Install one signed `owlspace` binary and optionally run it as a per-user service. Upgrades replace that binary after draining work; profiles, project files, and the receipt ledger stay in place.

| Action  | What success means                                                                     |
| ------- | -------------------------------------------------------------------------------------- |
| Install | The verified binary runs; report user service and shell resolution separately.         |
| Upgrade | The candidate runs with compatible IPC and state, or the previous binary is restored.  |
| Remove  | The requested OwlSpace component is removed; local files and external runtimes remain. |

## Installation provenance

Standalone installers (`install.sh` for macOS/Linux and `install.ps1` for Windows) verify the Ed25519 release-manifest signature and the target binary's SHA-256 before writing it. Keep trust roots independent of the downloaded release. Record source and executable path in `install-receipt.json`; distinguish standalone from package-manager ownership. Re-running installation repairs owned installation pieces without replacing profiles or taking ownership of a different package. Detect PATH shadowing and report the installed path and the executable the shell actually resolves.

Standalone installation registers and starts the [per-user service](profiles-and-daemon.md#daemon-and-local-control) by default without credentials; `--no-daemon` skips registration. On partial success, report a usable binary separately from service failure and give a retry or foreground command. Avoid writing broad service or credential permissions to make a headless environment appear ready.

## Drain and service control

Stopping, updating, or removing OwlSpace never terminates or uninstalls an attached shared server or desktop app. Manual stop, restart, and replacement first close admission to new deliveries and preserve existing durable receipts. Allow running work to settle and resolve ambiguous transitions within a bounded wait. Preserve already accepted pending receipts for recovery; never start new work to empty the queue. An active invocation crosses a daemon restart only if the adapter can prove continuity and reattach without replay or loss of fence. Continue lease management and terminal reporting while draining.

If the bounded drain times out, report remaining invocations and leave the daemon running unless the operator used `daemon stop --force`. Resume admission on the still-running daemon after a deferred stop, restart, or upgrade. `upgrade --force` does not bypass the drain. Explicit force stops the local daemon without waiting for active invocations to settle. Preserve receipts for recovery and report unverified external stop as unknown. Stop completes when the supervisor and IPC confirm the service is down; restart completes when compatible IPC is ready again.

## Signed replacement and rollback

Enrolled standalone daemons default to `upgrade.mode = "auto"` on `upgrade.channel = "stable"`. Checks run roughly every six hours with jitter; `notify` reports only, `off` disables background checks, and `prerelease` opts into the prerelease channel. `upgrade --check` does not apply a change. Auto upgrades require verified standalone provenance and strictly increasing versions. A manual downgrade requires both `--version` and `--allow-downgrade`; replacing a package-manager installation requires explicit manual `--force`. The upgrader fetches public release artifacts without deployment or usage data.

Serialize replacement. Stage on the installation volume, verify the [signed release manifest and target digest](../10-pwa-ui-operations-and-tech-stack.md#cli-release-and-cross-platform-ci), and only then execute candidate `--version` and `self-check`. Support trusted Ed25519 root rotation without trusting a key delivered solely by the candidate. Verify compatibility with the current local state and negotiated protocol before undertaking replacement where that information is available. A check or drain failure leaves the old installation usable.

Keep the previous binary and replace the executable atomically on the same volume. Verify the candidate version, compatible IPC, readable profiles and credentials, and ledger access after startup. Remote outage alone does not fail local verification. If startup verification fails, restore and restart the previous binary; do not retry that candidate automatically. Without a service, verify the binary and state without registering one. Keep the live ledger and credentials during rollback; defer replacement if the prior binary could not recover them.

## Removal

| Operation             | Completion boundary                                                                                                                                                                   |
| --------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Integration uninstall | Remove still-owned, unmodified assets and reverse still-owned edits. Preserve Working Memory and user changes.                                                                        |
| Profile remove        | Drain that profile, close carriers, stop admission, and remove active local configuration and its credential references. Report any unresolved work and remote revocation separately. |
| Daemon uninstall      | Drain and deregister the user service; keep binary, profiles, and user data.                                                                                                          |
| Binary uninstall      | Deregister the standalone service and remove owned executable installation files. Delegate package-managed removal to its manager.                                                    |

Local teardown preserves local artifacts, user edits, [project directories](project-workspaces.md), and recoverable records unless the user explicitly requests data deletion. Report unresolved invocations separately from cleanup. Remove active profile secrets only when reconciliation can proceed without them; otherwise leave removal pending. Removal does not certify that a native invocation stopped. Show affected profiles and the PWA route for server revocation. Offline completion says **Removed locally; server revocation unverified**. Neither removing local credentials nor deleting a service revokes a server registration or an Agent identity used elsewhere.
