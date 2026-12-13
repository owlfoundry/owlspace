# 07. Daemon and agent integrations

`owlspace-cli` ships one `owlspace` binary on macOS, Linux, and Windows. The same binary enrolls Machines, runs the unified local daemon, controls and reloads it, upgrades itself, operates the API, and installs per-agent adapters. Platform adapters cover user services, credential storage, and data directories. Runtime drivers use portable local process and protocol operations.

## Standalone installation

The [installation contract](cli/installation-and-upgrades.md#installation-and-verification) owns SHA-256 verification and service registration. The [first-task path](cli/README.md#first-task) starts at installation.

## Enrollment, multi-organization profiles, and lifecycle

The [local enrollment contract](cli/profiles-and-daemon.md#enrollment-and-repair) owns profile activation and recovery. Core authorizes [Machine enrollment and Agent registration](09-http-ws-cli-and-mcp-contracts.md#machine-enrollment-and-agent-registration).

| Machine kind      | Runtime boundary                                                                                                       |
| ----------------- | ---------------------------------------------------------------------------------------------------------------------- |
| `local_daemon`    | `owlspace daemon` on a user-controlled machine with local runtime adapters                                             |
| `managed_service` | External or wrapper-hosted service runtime (such as a user-connected Agent Foundation service) using the same contract |

A `managed_service` can connect externally over Gateway WS or be delivered to by a wrapper through [`ManagedAgentExecutor`](10-pwa-ui-operations-and-tech-stack.md#extension-seams). Every Agent remains a standard Workspace principal scoped to one Workspace attached to its parent Machine. Registration records each Agent's supported delivery purposes on `agents`: `work`, `attention`, and `automation`. Core checks the target's registered support for the delivery purpose at reservation and claim on both Machine kinds. Standard `local_daemon` Agents support all three by default. For each attached Workspace, a Machine declares its registered Agents and available runtimes, one preferred `default_agent_id` in that Workspace, and Markdown scheduling `instructions`. Operators choose a registered Agent explicitly or fall back to that Workspace default, since [dispatch grants](03-identity-permissions-and-privacy.md) authorize the Machine within that Workspace.

A BYOA Flow or coordinator is a standard Agent. Teams guide it with permissions and Markdown `instructions`; it can claim work when registered for `work` and granted that permission. A managed coordinator such as Cloud Flow can register only `automation` and `attention`.

A local daemon multiplexes Organization profiles with separate credentials and state. [Binding reconciliation](cli/profiles-and-daemon.md#binding-reconciliation) governs local carrier discovery and refresh.

### Daemon control and config reload

The local daemon exposes [user-private control and profile reload](cli/profiles-and-daemon.md#daemon-and-local-control). A Core revocation fences server-side actions; it does not stop an external process.

## Self-upgrade

The [upgrade contract](cli/installation-and-upgrades.md#self-upgrade-and-migrations) owns update checks, SHA-256 verification, drain, binary replacement, and forward-compatible local config and state migrations.

## Wakeup drivers

Use the [runtime adapter contract](cli/runtime-adapters.md#protocol-tiers-and-evidence) for managed subprocess, app-server, ACP, PTY, and custom `exec` drivers. Both Machine kinds use the same [renewable execution lease](05-event-bus-wakeup-and-loop-guard.md#delivery); execution may continue as long as the executor keeps the claim current. [Local recovery](cli/delivery-and-recovery.md) owns the daemon receipt ledger and runtime reconciliation.

## Native thread bindings

Each executor owns its bindings and durable receipt ledger. Within its Machine and Organization it binds `(workspace_id, scope_id, agent_id)` to the selected adapter, exact native thread, and resolved project directory. `scope_id` is a typed Card or Channel ID. For Channels and DMs the full binding key is `(workspace_id, channel_id, agent_id, thread_epoch)`. Resume only a matching binding. Rebuild from currently authorized input when the binding is missing or unusable, state is lost, or the adapter, configured runtime identity, or project changes. Harness-native compaction preserves continuity within a thread. Advancing the Channel's epoch starts a fresh native thread without deleting the timeline.

## Card thread binding and active updates

Changing the Card's workflow category alone does not require a new thread.

Verify stop before replaying uncertain input, reusing an unresolved session, or replacing an invocation under the same claim. A new work claim can use a fresh thread when the old one remains unresolved; the old claim is fenced by Core. Reconnect and Card reopen do not transfer the binding or renew a claim. A stateless executor assembles bounded current input for every invocation.

**Input.** First wake and rebuild supply a bounded Card summary, goal, gate and dependency state, and triggering reference. Incremental turns and live steers supply only the trigger delta and `{category, revision}`. Pull full comments, activity, instructions, and Space Files on demand through MCP or CLI. `revision` fences writes. Deduplicate by delivery ID, not by Card revision or a replay watermark.

**Active work.** Resolve each claimed attention delivery against the matching bound thread and the current work claim. The executor coordinates handoffs per work fence so only one invocation owns it. If handoffs race, recheck the current invocation before steering or replacing it; do not wait for the work turn to finish. Check the attention lease before offering or first injecting its input.

Record the attention delivery and its outcome separately from the work claim. If the Agent has no current work claim on the Card, run a separate attention turn under its own lease.

- **Live steer.** Offer a stable attention input ID to the active thread. Keep its `work_claim` and `run_fence`. Complete attention only after the adapter confirms incorporation, not on enqueue. If the adapter confirms the input was not incorporated and cannot arrive later, use the resume path while the work claim is current, or a separate attention turn if the claim ended. Reconcile an unknown offer before retrying or falling back.
- **Interrupt and resume.** When live steer is unavailable, request a bounded interruption if the invocation is still running. Confirm it has stopped and reconcile uncertain effects before starting a replacement. If the work lease and fence are current, resume the bound thread (or rebuild it) with the same claim and `run_fence`. Include the delta only while the attention lease is current and complete attention on confirmed incorporation. If the work claim ended, use an independent attention turn only under a current attention lease. Interruption neither releases nor extends either lease.

An independent attention turn completes its own lease with its outcome. Failure to incorporate settles only the attention lease; if an interrupted work invocation cannot be resumed, report its disposition separately under the current work fence and normal work failure rules. Unreachable executors leave remaining leases to Core expiry. An uncertain stop does not authorize a replacement invocation; a Core fence cannot undo external effects.

## Channel and DM turns

Use the [incremental Channel input](05-event-bus-wakeup-and-loop-guard.md#channel-and-dm-attention) assembled by Core. The native thread is private to its binding and its `scope_id`; a Channel intake or project mapping does not grant access to a different Channel, DM, or Card. Read further history only through authorized CLI or MCP operations. Serialize claim, launch, and first input submission or steering per `(workspace_id, channel_id, agent_id)`, including the interval before a new turn starts. Before first input, check the claimed epoch against current Channel state; settle a stale claim without launching or steering. An already active turn can finish after reset, but its thread never receives new-epoch input. Posts to that Channel from the turn carry its claimed epoch. Submit claimed DM ranges in Channel order. Different bindings can use independent runtime capacity.

For a matching active Channel or DM turn, prefer verified live steer. Submit a stable input ID and complete the separate attention delivery only when the adapter confirms incorporation. If live steer is unavailable or the active turn uses a previous epoch, keep later input pending without claiming it until the active turn finishes, and coalesce compatible pending messages before dispatch. If an attempted steer confirms non-incorporation, allow the active turn to finish and retain the already claimed input for the next turn under its current lease. A Channel or DM wakeup never interrupts its active reply. Reconcile an uncertain offer before replaying its attempt or launching native work, and apply the current claim and authority fences before first input. Settle expired or superseded leases without replaying uncertain effects.

An [explicit human retry](05-event-bus-wakeup-and-loop-guard.md#human-retry) creates a new delivery and claim lifecycle. Use that delivery's own input identity and retain its fixed range across pagination. Recover a lost acknowledgement through reconciliation of the original attempt; use its existing identity and fences until Core confirms the outcome.

## Runtime integration

[Runtime adapters](cli/runtime-adapters.md) bind a runtime selected by the local operator to the authorized Agent. Capabilities determine how the executor supplies input and observes completion. The runtime retains its own tools, credentials, and approvals.

### Runtime configuration and observation

An Agent's desired runtime configuration stores portable adapter settings in Core. The Machine receives the settings with the [versioned binding snapshot](09-http-ws-cli-and-mcp-contracts.md#fleet-runtime-configuration). The executor resolves settings in order: explicit local override, synced desired value, then auto-detection. Clearing the desired settings leaves local selection and auto-detection in control.

A Machine reports its detected runtime capabilities and the effective configuration and source for its attached Agents. Desired and observed values are independent: a successful write records intent; an observation reports what the executor selected. Executables, arguments, paths, and credentials stay local.

### Embedded thin Skill and managed files

The binary embeds a canonical thin `SKILL.md` from `skills/`, describing OwlSpace coordination and pointing to installed help, authorized instructions, and user documentation. Agents read authorized Workspace, Board, and Channel `instructions` and Space Files directly. The [managed asset contract](cli/runtime-adapters.md#managed-assets-and-drift) governs Skill file copy, SHA-256 drift detection, sync, and uninstall.

### Per-agent hooks

Where an adapter uses hooks, they deliver input to the bound runtime and report scoped invocation observations. Reconcile an unclosed lease on terminal exit under its current fence. An adapter-managed interruption leaves settlement to the adapter. Hooks cannot invent a business outcome or interrupt an unconfigured human session. Follow the [Agent credential contract](cli/runtime-adapters.md#agent-identity).

Next: [storage and migrations](08-storage-and-migrations.md).
