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

On timeout, upgrade returns deferred and resumes the old service. Manual stop and restart return `not_stopped` and leave the service running; an operator can request a separate owned invocation stop. An unresolved external invocation is never reported killed. A stop completes when the supervisor confirms the service stopped and IPC is no longer serving. Restart completes when a new daemon answers compatible ready IPC; report remote connectivity independently.

## Signed replacement and rollback

Enrolled standalone daemons default to `upgrade.mode = "auto"` on `upgrade.channel = "stable"`. Checks run roughly every six hours with jitter; `notify` reports only, `off` disables background checks, and `prerelease` opts into the prerelease channel. `upgrade --check` does not apply a change. Auto upgrades require verified standalone provenance and strictly increasing versions. A manual downgrade requires both `--version` and `--allow-downgrade`; replacing a package-manager installation requires explicit manual `--force`. The upgrader fetches public release artifacts without deployment or usage data.

Serialize replacement. Stage on the installation volume, verify the [signed release manifest and target digest](../10-pwa-ui-operations-and-tech-stack.md#cli-release-and-cross-platform-ci), and only then execute candidate `--version` and `self-check`. Support trusted Ed25519 root rotation without trusting a key delivered solely by the candidate. Verify compatibility with the current local state and negotiated protocol before undertaking replacement where that information is available. A check or drain failure leaves the old installation usable.

Preserve the previous binary during same-volume replacement. On Windows, persist swap/rollback paths before renaming the running image and publishing the new executable; an independent service or repair entry point recovers interrupted swaps before launch. Restart and verify the candidate version and local IPC, readable profile/credential references, and receipt ledger. Remote outage alone does not fail local verification. Restore and restart the previous binary if verification fails; suppress repeated automatic attempts at a candidate that fails startup. Without a service, verify the installed binary and local state without registering one.

Keep the ledger and profile data readable by the rollback version until the rollback window closes. Defer destructive migration; if compatibility cannot be established, defer upgrade. Rollback replaces the executable, never a stale snapshot of the receipt ledger or credential store. Remove the retained old binary only after verification and once no process holds it.

## Removal

| Operation             | Completion boundary                                                                                                                                                                   |
| --------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Integration uninstall | Remove still-owned, unmodified assets and reverse still-owned edits. Preserve Working Memory and user changes.                                                                        |
| Profile remove        | Drain that profile, close carriers, stop admission, and remove active local configuration and its credential references. Report any unresolved work and remote revocation separately. |
| Daemon uninstall      | Drain and deregister the user service; keep binary, profiles, and user data.                                                                                                          |
| Binary uninstall      | Deregister the standalone service and remove owned executable installation files. Delegate package-managed removal to its manager.                                                    |

Local teardown preserves local artifacts, user edits, [project directories](project-workspaces.md), and recoverable records unless the user explicitly requests data deletion. Report unresolved invocations separately from cleanup. Remove active profile secrets only when reconciliation can proceed without them; otherwise leave removal pending. Removal does not certify that a native invocation stopped. Show affected profiles and the PWA route for server revocation. Offline completion says **Removed locally; server revocation unverified**. Neither removing local credentials nor deleting a service revokes a server registration or an Agent identity used elsewhere.
