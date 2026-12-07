# 07. Daemon and agent integrations

`owlspace-cli` ships one `owlspace` binary on macOS, Linux, and Windows. The same binary enrolls Machines, runs the unified local daemon, controls and reloads it, upgrades itself, operates the API, and installs per-agent adapters. Platform adapters cover user services, credential storage, and data directories. Runtime drivers use portable process, HTTP, or file operations.

## Standalone installation

The one-line installers (`install.sh` on macOS/Linux and `install.ps1` on Windows) verify the Ed25519-signed release manifest and target binary's SHA-256 before installing. Record installation provenance and install location in `install-receipt.json`; distinguish `standalone` installations from package-manager installations.

By default, the installer registers and starts the per-user service through `launchd` on macOS, `systemd --user` on Linux, or Windows Task Scheduler. `--no-daemon` skips service registration and startup. If Linux has no user systemd bus, as in some headless or container environments, install the binary, report that the service did not start, and identify foreground daemon mode. An unconfigured daemon remains idle and makes zero outbound connections, including update checks. Successful `owlspace enroll` activates the newly persisted profile through local IPC reload if the daemon is running; otherwise, the profile loads on next startup.

## Enrollment, multi-organization profiles, and lifecycle

An authorized human generates a one-time enrollment code in the PWA for an Organization (optionally selecting initial Workspace bindings within that Organization), valid for 10 minutes. On the target machine, run `owlspace enroll https://space.example --profile <name>` and paste the code into the no-echo prompt, or supply it on stdin. Never pass a code in a process argument or URL query. Verify HTTPS and reject redirects; loopback HTTP requires explicit development mode.

The CLI generates and persists an installation `machine_id` scoped to the local profile `(deployment_url, organization_id)` before redemption. The Core atomically consumes the code, binds that `machine_id` to the issuing human's Organization (and any initial `workspace_machines` bindings), and reveals one high-entropy long-lived Machine Credential in a `no-store` response. Persist it in an OS credential store or explicit access-restricted credential store keyed by profile. If local storage fails after redemption, report the consumed enrollment and revoke or rotate explicitly. Enrollment and reconnect never replace an existing credential implicitly. Within one Organization, attaching or detaching additional Workspaces (`workspace_machines`) reuses the same enrolled Machine and credential without re-enrolling; enrolling into separate Organizations (for example personal, a friend's, and a company Organization) creates separate isolated profiles with distinct `machine_id`s and credentials.

| Machine kind      | Runtime boundary                                                                                                       |
| ----------------- | ---------------------------------------------------------------------------------------------------------------------- |
| `local_daemon`    | `owlspace daemon` on a user-controlled machine with local runtime adapters                                             |
| `managed_service` | External or wrapper-hosted service runtime (such as a user-connected Agent Foundation service) using the same contract |

A `managed_service` can connect externally over Gateway WS or be delivered to by a wrapper through [`ManagedAgentExecutor`](10-pwa-ui-operations-and-tech-stack.md#extension-seams). Every Agent remains a standard Workspace principal scoped to one Workspace attached to its parent Machine. Both Machine kinds can receive [scheduled and event wakeups](05-event-bus-wakeup-and-loop-guard.md#schedules-and-event-triggers) in addition to direct work and notifications. For each attached Workspace, a Machine declares its registered Agents and available runtimes, one preferred `default_agent_id` in that Workspace, and Markdown scheduling `instructions`. Operators choose a registered Agent explicitly or fall back to that Workspace default, since [dispatch grants](03-identity-permissions-and-privacy.md) authorize the Machine within that Workspace.

Run one unified `owlspace daemon` process per OS user as a user service or in the foreground. The daemon multiplexes all configured Organization profiles—maintaining strict credential, receipt, and state isolation per profile—and fetches each profile's authoritative Workspace bindings via authenticated Machine HTTP (`GET /api/machine/v1/bindings`) at startup, on `owlspace daemon reload`, on reconnect, and on bounded backoff when a Machine currently has zero bound Workspaces. For each bound Workspace, the daemon opens one lightweight outbound WebSocket carrier (starting each daemon process with a fresh `generation`). Each admitted Workspace connection receives a server-issued `connection_epoch` that advances on reconnect while preserving `machine_id` and daemon generation. Edge `ping`/`pong` checks carrier reachability without refreshing credentials or waking the Core; initial presence and capability changes travel inbound as forwarded WS events (`/internal/v1/ws/event`), while `bindings_changed` control frames travel outbound from Core (`/internal/v1/ws/push`) so connected daemons promptly re-fetch bindings and open or close Workspace carriers (with Workspace detach also enforced deterministically via `/internal/v1/ws/kick`). Presence represents the last-known connection view reconciled by disconnect notices and delivery outcomes; server authority is fenced strictly by connection epoch and credential version.

### Daemon control and config reload

- **Local control channel:** Expose a user-only local control endpoint (mode `0600` Unix domain socket on macOS/Linux, user-ACL named pipe on Windows) for `owlspace daemon status|logs|reload|stop|restart` without exposing any network listener.
- **Hot config reload (`owlspace daemon reload`):** Re-read profile configuration, runtime adapters, and local driver settings without dropping healthy unmodified WS carriers or duplicating pending/in-flight receipts; apply added or removed profiles cleanly.
- Resume with bounded reconnect backoff and a per-profile durable local receipt ledger. Revocation fences server-side actions and closes carriers across bound Workspaces; it does not stop an external runtime process.

## Signed self-upgrade

The enrolled standalone daemon defaults to `upgrade.mode = "auto"` on `upgrade.channel = "stable"`. `notify` checks and reports an available upgrade without applying it; `off` disables background checks. `prerelease` selects the prerelease channel. Background checks run roughly every six hours with jitter. Manual `owlspace upgrade --check` reports availability without applying changes. Automatic upgrades accept only versions strictly greater than the running version; an explicit downgrade requires both `--version <ver>` and `--allow-downgrade`.

The binary reads `install-receipt.json` before replacement and refuses to overwrite Homebrew, Scoop, Winget, or Cargo installations without an explicit `--force` on a manual invocation. An automatic upgrade proceeds only for verified standalone provenance. The in-binary updater performs HTTPS download, signature verification, and replacement without a runtime shell, PowerShell, or `curl`. The [signed release artifacts](10-pwa-ui-operations-and-tech-stack.md#cli-release-and-cross-platform-ci) determine target, version, and digest. Trusted Ed25519 root public keys are embedded and support rotation; a key shipped only with the candidate cannot authenticate that candidate.

1. Serialize manual and automatic upgrades per installation. Stage the candidate on the same volume as the installed binary. Verify the detached Ed25519 signature over the manifest, then the target binary's SHA-256 against that manifest. Execute the staged `--version` and `self-check` only after verification. A failed check leaves the running service and binary untouched.
2. Quiesce the daemon over local IPC. In `draining_for_upgrade`, the daemon stops launching new work, keeps durable `pending` receipts, and waits a bounded time for ambiguous launch transitions and for active work that cannot survive a service restart to finish. If the wait expires, defer replacement and resume normal operation; recovery uses the existing receipt ledger.
3. Preserve a rollback copy (`owlspace.prev`, or the Windows old executable until verification) and replace by same-volume atomic rename. On macOS/Linux, preserve `owlspace.prev` before replacing the installed path. On Windows, record the swap and rollback paths durably before renaming the running `owlspace.exe` to `owlspace.exe.old.<pid>` and renaming the staged executable into place. Service entry and explicit repair can recover from that record without launching the installed `owlspace.exe`; if interrupted between renames, restore the previous executable before starting the service.
4. Restart the service and verify through local IPC that the candidate version is running and can open the profiles, credential references, and receipt ledger, independently of a remote connection. Preserve previous-version readability of this local state throughout the rollback window. If startup or health verification fails, restore the previous binary and restart it; quarantine a version that repeatedly crashes at startup. Keep a recoverable copy until the new service passes health verification. The next healthy Windows start cleans up old images when no process holds them.

For an installation without a daemon service, the same verification and recoverable replacement apply without service registration or startup.

## Wakeup drivers

| Driver          | Invocation contract                                                                                                                                                                                                |
| --------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `exec`          | Start a locally configured executable with an explicit argument vector, working directory, bounded execution, and a sanitized environment. Use a structured wakeup envelope, never a server-supplied command line. |
| Loopback `http` | POST the typed envelope to a locally configured loopback endpoint with a timeout and delivery idempotency key. Deny redirects and non-loopback destinations.                                                       |
| Atomic `inbox`  | Write the envelope to a temporary file, then publish it under the delivery ID with a same-volume atomic rename. The consumer deduplicates IDs and records disposition.                                             |

The registered adapter selects the driver. The daemon persists a receipt as pending before acknowledging it, then records invocation in progress and its disposition. Restart resumes pending invocations; ambiguous in-progress invocations follow the delivery recovery rule. The Agent uses its own credential to claim work, attention, or automation runs through the public API; the daemon keeps the Machine Credential. Attention and automation claims yield the relevant event, comment, or prompt context and a scoped execution context (`purpose = attention` or `purpose = automation`). Attention, automation, and notification wakeups grant no Card work claim.

For [Card attention and steering wakeups](05-event-bus-wakeup-and-loop-guard.md#card-attention-and-steering-wakeups) targeting an Agent that already holds an active local run for the same Card:

- **Steer-capable adapters** (such as session-aware loopback `http` runtimes or `managed_service` executors) deliver the `attention` envelope directly into the live session so the Agent can incorporate updated comments or instructions without interrupting its `run_fence`.
- **Single-turn or stateless adapters** (such as one-shot `exec` invocations) coalesce pending `attention` receipts per `(card_id, agent_id)` locally and launch a bounded follow-up turn once the current invocation exits (or immediately when idle), allowing the Agent to inspect current Card state and no-op, reply, or self-transition.

## Integration and Working Memory

Each Claude Code, Codex, Antigravity (`agy`), `a13n`, OpenClaw, and generic Custom adapter combines a [Wakeup Driver](#wakeup-drivers), the embedded thin `SKILL.md`, and a per-agent hook. Discover the runtime and use its supported skill and hook entry points. A Custom adapter uses an explicitly configured driver, target root, and hook entry points.

### Embedded thin Skill and managed files

The `owlspace` binary embeds a concise `SKILL.md` from canonical source under `skills/`. The file states when OwlSpace coordination applies, preserves credential isolation and the `ExecutionContext` requirement, and distinguishes server-side MCP operations from local CLI and daemon control. It points to [`owlspace` help](09-http-ws-cli-and-mcp-contracts.md#cli) for installed command syntax, live Workspace `instructions` for local policy, and online docs for workflows.

`owlspace integrate install` materializes `SKILL.md` and per-agent hooks as regular, manifest-owned files inside each harness's skill root. Stage writes in the target root and publish through atomic replacement; reject paths that escape through traversal, symlinks, or reparse points. The manifest records owned paths, SHA-256 digests, structured config edits, and preimages. Optional Workspace bundles use explicitly pinned, verified Space Files versions; activation requires the local owner's opt-in.

`sync` refreshes unmodified manifest-owned assets from the embedded version. After a successful self-upgrade, the upgraded binary runs the same refresh for existing integrations. Keep user edits, report drift in `diff` and `doctor`, and leave a retryable sync if refresh fails. `diff` previews intended changes; `doctor` diagnoses compatibility and drift without writes. `uninstall` removes only owned unmodified materializations and reverses owned config changes where preimages still apply.

### Per-agent hooks

A hook delivers the wakeup and injects its server-issued `ExecutionContext` only for a daemon-initiated or explicitly bound run. Runtime access uses that Agent's own credential, and the hook never exposes the Machine Credential. At turn exit, the hook checks the bound run for an unclosed lease and reports failure for reconciliation. It cannot invent a business result, replace the claim or completion API, or interrupt an unconfigured interactive human session.

Working Memory is an explicit locally curated file outside integration manifests. The installer may scaffold it; it never extracts, embeds, indexes, uploads, or overwrites it.

Next: [storage and migrations](08-storage-and-migrations.md).
