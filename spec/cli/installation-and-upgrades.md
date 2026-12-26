# Installation and upgrades

Install one SHA-256 verified `owlspace` binary and optionally run it as a per-user service. Upgrades replace that binary after draining work and migrate local state forward; profiles, project files, and the receipt ledger stay in place.

| Action  | What success means                                                                     |
| ------- | -------------------------------------------------------------------------------------- |
| Install | The verified binary runs; report user service and shell resolution separately.         |
| Upgrade | The SHA-256 verified candidate runs with compatible IPC and migrated local state.      |
| Remove  | The requested OwlSpace component is removed; local files and external runtimes remain. |

## Installation and verification

Standalone installers (`install.sh` for macOS/Linux and `install.ps1` for Windows) verify the target archive against `SHA256SUMS` before writing the binary. The default and `--source github` use GitHub Releases. `--source cdn` selects `https://dl.owlspace.app/cli/`. An explicit `--source` overrides `OWLSPACE_INSTALL_SOURCE`; `--base-url` selects a custom HTTPS mirror ahead of either. Windows uses `-Source`, `-BaseUrl`, and `-Version` with a local script or a downloaded script block.

Source selection does not grant consent for unattended updates. `--auto-upgrade` (`-AutoUpgrade` on Windows) initializes `upgrade.mode` to `auto` only when the user has not set a mode. After verifying the binary, the installer records the source and applies requested defaults through the binary's locked local configuration command. Identical reinstalls repair missing defaults, preserve explicit mode or source choices (including an existing custom mirror), and keep recorded CDN provenance when it supplies the default source. For older GitHub releases without upgrade configuration, use `--no-daemon` (`-NoDaemon` on Windows) for a CLI-only install; the installers reject requests that require policy support before activating those binaries.

With `--version`, installers read `SHA256SUMS` from the versioned release directory. Without it, installers resolve the version from the latest `SHA256SUMS`. Both then fetch the archive from the resolved version's immutable directory, using the [release path layout](../10-pwa-ui-operations-and-tech-stack.md#cli-release-and-cross-platform-ci).

Installation appends the standalone binary directory to the user's PATH by default when needed. Linux and macOS use the supported shell's startup configuration and print a command for the current terminal. Windows updates the user PATH and the PowerShell session running the installer. `--no-modify-path` skips all PATH changes (`-NoModifyPath` in PowerShell). The installer reports the installed path and any PATH shadowing separately. An identical rerun repairs owned installation pieces and keeps profiles. If the existing executable differs, the installer leaves it in place and points to `owlspace upgrade`.

Standalone installation registers and starts the [per-user service](profiles-and-daemon.md#daemon-and-local-control) by default without credentials; `--no-daemon` skips registration. On partial success, report a usable binary separately from service failure and give a retry or foreground command. Avoid writing broad service or credential permissions to make a headless environment appear ready.

## Drain and service control

Manual stop, restart, and replacement first close admission to new deliveries and preserve existing durable receipts. Allow running work to settle and reconcile dispatched claim requests with unknown outcomes within a bounded wait. Preserve already accepted pending receipts for recovery; never start new work to empty the queue. An active invocation crosses a daemon restart only if the adapter can recover the exact owned invocation without replay or loss of fence. Continue lease management and terminal reporting while draining. The daemon still answers status queries and accepts fetched-input observations that match a live invocation fence.

Graceful drain checks global configuration and the recovery ledgers of all persisted profiles, including profiles the daemon could not load. If local state cannot be verified or the bounded drain times out, leave the daemon running and reopen admission. Only `daemon stop --force` bypasses drain; it preserves receipts and reports an unverified external stop as unknown. If IPC versions disagree, forced stop can use the verified active OwlSpace user service registration. Stop completes when the supervisor and IPC confirm the service is down; restart completes when compatible IPC is ready again.

## Self-upgrade and migrations

`upgrade.mode` defaults to `off` when omitted. Saved `auto`, `notify`, and `off` remain explicit. `notify` reports available updates without applying them. `auto` also allows eligible idle installations to update. When enabled and at least one local profile exists, the daemon checks after a randomized startup delay and then roughly every six hours with jitter. A daemon with zero profiles stays offline. Manual `owlspace upgrade --check` works in all modes and reports `ahead` when the installed version exceeds the configured source's release.

The global policy selects one source. An explicit HTTPS `upgrade.base_url` selects a mirror. Otherwise `upgrade.source = "auto" | "cdn" | "github"` defaults to `auto`, which uses the CDN only for recorded CDN provenance and GitHub Releases otherwise. `cdn` pins `https://dl.owlspace.app/cli/`; `github` pins GitHub Releases. Enrollment and profile switching or removal leave this policy unchanged; connecting across distinct origins surfaces the shared policy and the command to adjust it.

CDN and mirror requests fail at their selected source if it is unavailable. A background check can retry the same source next cycle. An explicit one-shot `owlspace upgrade --source github` bypasses a configured mirror; a `--base-url` provided on that same command takes precedence. One-shot flags leave saved settings and source provenance intact. Checks against another endpoint do not replace the policy's recommendations or trip its failed-version breaker. Use `owlspace upgrade --configure --mode auto|notify|off` or `--configure --source auto|cdn|github` to change saved policy. Set a mirror with `--configure --base-url <https-url>` or remove it with `--configure --clear-base-url`.

The source's HTTPS origin is the trust anchor. Never accept an arbitrary download URL advertised by a remote server. Fetch the [release manifest, `SHA256SUMS`, and target archive](../10-pwa-ui-operations-and-tech-stack.md#cli-release-and-cross-platform-ci) without sending deployment, profile, credential, or usage data. Each download has a five-minute deadline and a 60-second read-idle timeout. Release archives are limited to 128 MiB.

Background `auto` runs replacement in a separate, one-shot supervisor job so it survives daemon drain. It applies only a strictly newer stable release on a standalone install running under the per-user service. The default install entry must be a regular file that matches the running executable. Symlinks and Windows reparse points do not establish standalone ownership.

Close admission and apply only with zero active invocations (`work`, `attention`, or `automation`); if busy, reopen admission and defer until idle. Treat background `auto` as `notify` for installs without standalone ownership, foreground `owlspace daemon` runs, releases marked `breaking: true`, or when the installed version is older than the release's `min_auto_upgrade_from`. Record a failed target version locally and skip automatic retries of that version until a newer release appears or the operator retries with `owlspace upgrade`. Replacing a package-manager installation requires explicit manual `--force`.

Lock the upgrade journal per state root and serialize replacement and recovery per canonical installed executable path within the OS account, including when the same executable serves multiple `OWLSPACE_HOME` roots. Stage the candidate beside the installed executable, verify its SHA-256 digest against the manifest and `SHA256SUMS`, and run candidate `--version` and a read-only local self-check before draining. A pre-swap verification or drain failure leaves the existing binary usable. Unix atomically renames the staged image over the executable and syncs the parent directory. Windows renames the executable to `.old` before promoting the staged image. The upgrade journal records the in-progress swap and its verified images. Recovery restores the old image if Windows promotion fails, or completes forward verification after promotion because the new binary may already have migrated state.

`status` and `doctor` report the configured upgrade mode, available release, failed-version breaker, and interrupted swap from local state. Run `owlspace upgrade` to recover an interrupted replacement. If Windows stopped between renames and `owlspace.exe` is missing, run `recover.exe upgrade` from the `.owlspace-upgrade-*` directory next to the binary with the same state root.

Maintain forward-compatible schema and configuration migrations across upgrades: local CLI configuration, profiles, and the receipt/ledger database carry explicit schema versions and migrate forward cleanly on startup without losing profiles, credentials, or unresolved receipts. When restarting the service after replacement, verify compatible IPC, readable profiles and credentials, and ledger access; remote outage alone does not fail local verification. Without a service, verify the binary and local state without registering one.

After local state migration and verification, the promoted executable runs the non-destructive [`integrate sync` pass](runtime-adapters.md#managed-assets-and-drift) using its embedded Skill and hook files. Refresh unmodified OwlSpace-owned files atomically, preserve user edits, and report `skill_drifted` in `status` and `doctor`. Path and permission failures are warnings; they neither block daemon startup nor roll back the binary.

## Removal

| Operation             | Completion boundary                                                                                                                                                                                                               |
| --------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Integration uninstall | Remove still-owned, unmodified OwlSpace Skill files tracked in the drift manifest. Leave user edits and external configuration untouched.                                                                                         |
| Profile remove        | Drain that profile, close carriers, stop admission, and remove active local configuration and its credential references. Report any unresolved work and remote revocation separately.                                             |
| Daemon uninstall      | Drain and deregister the user service; keep binary, profiles, and user data.                                                                                                                                                      |
| Binary uninstall      | Confirm the operation, drain and deregister the owned service, and remove the standalone executable. Windows reports deletion scheduled after exit. Delegate package-managed binary removal to its manager after service cleanup. |

`owlspace uninstall` works without a registered service or initialized state. Uninstall excludes concurrent replacement of the same executable across state roots. Resolve an interrupted swap with `owlspace upgrade` before removal.

On Windows, uninstall renames the verified executable while holding the replacement lock. Delayed cleanup targets only that unique renamed file, so subsequent installations can safely reuse the original path. Uninstall removes an old upgrade image only when it matches the saved SHA-256 and is no longer in use.

`--purge-data` checks all local profile candidates under the state lock before removing data. Pending enrollments, unreadable profile state, and unsettled or unreadable recovery ledgers block purge before service deregistration. Preserve their journals and credentials for recovery. Teardown preserves [project directories](project-workspaces.md), external runtimes, and remote registrations. Removal does not certify that a native invocation stopped.

Standalone and package-managed uninstall both report the affected local Machine profiles and the **Machines** page in the PWA for credential revocation. If local inventory is unreadable and no purge was requested, the affected-profile list is unknown (`null`). A completed local purge reports **Removed locally; server revocation unverified**. Neither removing local credentials nor deleting a service revokes a server registration or an Agent identity used elsewhere.
