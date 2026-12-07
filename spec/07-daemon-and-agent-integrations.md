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

A `managed_service` can connect externally over Gateway WS or be delivered to by a wrapper through [`ManagedAgentExecutor`](10-pwa-ui-operations-and-tech-stack.md#extension-seams). Every Agent remains a standard Workspace principal scoped to one Workspace attached to its parent Machine. Registration records each Agent's supported delivery purposes on `agents`: `work`, `attention`, `automation`, and `notification`. Core checks the target's registered support for the delivery purpose at reservation and claim on both Machine kinds. Standard `local_daemon` Agents support all four by default. For each attached Workspace, a Machine declares its registered Agents and available runtimes, one preferred `default_agent_id` in that Workspace, and Markdown scheduling `instructions`. Operators choose a registered Agent explicitly or fall back to that Workspace default, since [dispatch grants](03-identity-permissions-and-privacy.md) authorize the Machine within that Workspace.

A BYOA Flow or coordinator is a standard Agent. Teams guide it with permissions and Markdown `instructions`; it can claim work when registered for `work` and granted that permission. A managed coordinator such as Cloud Flow can register only `automation` and `attention`.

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

The registered adapter selects the driver. The daemon persists a receipt before acknowledging delivery, then records invocation and its disposition. The Agent uses its own authority to [claim](09-http-ws-cli-and-mcp-contracts.md#agent-wakeup-and-claim); the daemon keeps the Machine Credential. Restart recovers pending receipts. An ambiguous invocation is retried only if the runtime can reconcile by a stable input ID or deduplicate it; a resume command alone does not provide this guarantee.

## Card thread binding and active updates

The daemon stores `(workspace_id, card_id, agent_id) -> { adapter_namespace, runtime_thread_id }` in the per-profile receipt store. A `managed_service` executor owns the equivalent binding and durable receipt on its side. The runtime namespace identifies where the thread can be resumed. Reconnects and Card reopens do not transfer the binding or renew a work claim. A new installation, missing thread, unusable runtime state, or changed thread isolation boundary rebuilds from current authorized Card state. A binding grants no authority to read a Card or act on it.

**Input.** First wake and rebuild supply a bounded Card summary, Card objective, gate and dependency state, and triggering reference. Read any linked [Board Goal](04-kanban-state-machine-and-handoffs.md#goals) through current authorized reads. Incremental turns and live steers supply only the trigger delta and `{category, revision, content_version}`. Pull full comments, versions, instructions, and Space Files on demand through MCP or CLI. `revision` fences writes; `content_version` identifies Card content. Deduplicate by delivery ID, not by Card revision or a replay watermark.

**Active work.** Resolve each claimed attention delivery against the matching bound thread and the current work claim. The executor coordinates handoffs per work fence so only one invocation owns it. If handoffs race, recheck the current invocation before steering or replacing it; do not wait for the work turn to finish. Check the attention lease before offering or first injecting its input.

Record the attention delivery and its outcome separately from the work claim. If the Agent has no current work claim on the Card, run a separate attention turn under its own lease.

- **Live steer.** Offer a stable attention input ID to the active thread. Keep its `work_claim` and `run_fence`. Complete attention only after the adapter confirms incorporation, not on enqueue. If the adapter confirms the input was not incorporated and cannot arrive later, use the resume path while the work claim is current, or a separate attention turn if the claim ended. Reconcile an unknown offer before retrying or falling back.
- **Interrupt and resume.** When live steer is unavailable, request a bounded interruption if the invocation is still running. Confirm it has stopped and reconcile uncertain effects before starting a replacement. If the work lease and fence are current, resume the bound thread (or rebuild it) with the same claim and `run_fence`. Include the delta only while the attention lease is current and complete attention on confirmed incorporation. If the work claim ended, use an independent attention turn only under a current attention lease. Interruption neither releases nor extends either lease.

An independent attention turn completes its own lease with its outcome. Failure to incorporate settles only the attention lease; if an interrupted work invocation cannot be resumed, report its disposition separately under the current work fence and normal work failure rules. Unreachable executors leave remaining leases to Core expiry. An uncertain stop does not authorize a replacement invocation; a Core fence cannot undo external effects.

## Integration and Working Memory

Each Claude Code, Codex, Antigravity (`agy`), `a13n`, OpenClaw, and generic Custom adapter combines a [Wakeup Driver](#wakeup-drivers), the embedded thin `SKILL.md`, and a per-agent hook. Discover the runtime and use its supported skill and hook entry points. A Custom adapter uses an explicitly configured driver, target root, and hook entry points.

### Embedded thin Skill and managed files

The `owlspace` binary embeds a concise `SKILL.md` from canonical source under `skills/`. The file states when OwlSpace coordination applies, preserves credential isolation, and distinguishes server-side MCP operations from local CLI and daemon control. It points to [`owlspace` help](09-http-ws-cli-and-mcp-contracts.md#cli) for installed command syntax, live Workspace `instructions` for local policy, and online docs for workflows.

`owlspace integrate install` materializes `SKILL.md` and per-agent hooks as regular, manifest-owned files inside each harness's skill root. Stage writes in the target root and publish through atomic replacement; reject paths that escape through traversal, symlinks, or reparse points. The manifest records owned paths, SHA-256 digests, structured config edits, and preimages. Optional Workspace bundles use explicitly pinned, verified Space Files versions; activation requires the local owner's opt-in.

`sync` refreshes unmodified manifest-owned assets from the embedded version. After a successful self-upgrade, the upgraded binary runs the same refresh for existing integrations. Keep user edits, report drift in `diff` and `doctor`, and leave a retryable sync if refresh fails. `diff` previews intended changes; `doctor` diagnoses compatibility and drift without writes. `uninstall` removes only owned unmodified materializations and reverses owned config changes where preimages still apply.

### Per-agent hooks

A hook delivers model input to the bound runtime and uses the Agent Credential for authorized tool calls, keeping the Machine Credential private. On terminal exit, reconcile an unclosed lease under its current fence. An adapter-managed interruption leaves lease settlement to the adapter; it is not a terminal result. The hook cannot invent a business outcome or interrupt an unconfigured human session.

Working Memory is an explicit locally curated file outside integration manifests. The installer may scaffold it; it never extracts, embeds, indexes, uploads, or overwrites it.

Next: [storage and migrations](08-storage-and-migrations.md).
