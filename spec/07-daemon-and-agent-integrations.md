# 07. Daemon and agent integrations

`owlspace-cli` ships one `owlspace` binary on macOS, Linux, and Windows. The same binary enrolls Machines, runs the unified local daemon, controls and reloads it, upgrades itself, operates the API, and installs per-agent adapters. Platform adapters cover user services, credential storage, and data directories. Runtime drivers use portable process, HTTP, or file operations.

## Standalone installation

The [installation contract](cli/installation-and-upgrades.md#installation-provenance) owns signature verification, installation provenance, and service registration. The [first-task path](cli/README.md#first-task) starts at installation.

## Enrollment, multi-organization profiles, and lifecycle

The [local enrollment contract](cli/profiles-and-daemon.md#enrollment-and-repair) owns profile activation and recovery. Core authorizes [Machine enrollment and Agent pairing](09-http-ws-cli-and-mcp-contracts.md#machine-enrollment-and-agent-pairing).

| Machine kind      | Runtime boundary                                                                                                       |
| ----------------- | ---------------------------------------------------------------------------------------------------------------------- |
| `local_daemon`    | `owlspace daemon` on a user-controlled machine with local runtime adapters                                             |
| `managed_service` | External or wrapper-hosted service runtime (such as a user-connected Agent Foundation service) using the same contract |

A `managed_service` can connect externally over Gateway WS or be delivered to by a wrapper through [`ManagedAgentExecutor`](10-pwa-ui-operations-and-tech-stack.md#extension-seams). Every Agent remains a standard Workspace principal scoped to one Workspace attached to its parent Machine. Registration records each Agent's supported delivery purposes on `agents`: `work`, `attention`, `automation`, and `notification`. Core checks the target's registered support for the delivery purpose at reservation and claim on both Machine kinds. Standard `local_daemon` Agents support all four by default. For each attached Workspace, a Machine declares its registered Agents and available runtimes, one preferred `default_agent_id` in that Workspace, and Markdown scheduling `instructions`. Operators choose a registered Agent explicitly or fall back to that Workspace default, since [dispatch grants](03-identity-permissions-and-privacy.md) authorize the Machine within that Workspace.

A BYOA Flow or coordinator is a standard Agent. Teams guide it with permissions and Markdown `instructions`; it can claim work when registered for `work` and granted that permission. A managed coordinator such as Cloud Flow can register only `automation` and `attention`.

A local daemon multiplexes Organization profiles with separate credentials and state. [Binding reconciliation](cli/profiles-and-daemon.md#binding-reconciliation) governs local carrier discovery and refresh.

### Daemon control and config reload

The local daemon exposes [user-private control and profile reload](cli/profiles-and-daemon.md#daemon-and-local-control). A Core revocation fences server-side actions; it does not stop an external process.

## Signed self-upgrade

The [upgrade contract](cli/installation-and-upgrades.md#signed-replacement-and-rollback) owns channels, signature verification, drain, binary replacement, and rollback.

## Wakeup drivers

Use the [runtime adapter contract](cli/runtime-adapters.md#protocol-tiers-and-evidence) for local process, loopback, and inbox drivers. Both Machine kinds use Core delivery and claim fences; [local recovery](cli/delivery-and-recovery.md) owns the daemon receipt ledger and runtime reconciliation.

## Card thread binding and active updates

Each executor owns its binding and durable receipt. Within its Machine/Organization boundary it binds `(workspace_id, card_id, agent_id)` to an adapter namespace, runtime thread ID, and isolation context. The namespace identifies where the thread can be resumed. The isolation context includes the authorized execution boundary and the presence and identity of the current Blocking Gate. Entry into a gate, replacement with a different gate ID, and exit from a gate each require a fresh context. For a local Task Manager the context also includes the execution topology, native server namespace and incarnation where applicable, and the selected [project route and the runtime execution policy](cli/project-workspaces.md#run-in-the-selected-project). Any change to those values requires a fresh context. Before resuming, verify the same server incarnation and exact native session. After an incarnation change, observations about the old session serve only to reconcile the prior input and verify stop, even if the server retained the thread. Never reuse input whose current access cannot be established.

A new executor installation, missing thread, unusable runtime state, or changed isolation context rebuilds from bounded current authorized Card state. The executor verifies non-start or stop of the old invocation before replacing it. Reconnect and Card reopen do not transfer the binding or renew a work claim. A binding grants no data or action authority. A stateless executor assembles bounded current authorized input for each invocation without retaining a thread.

**Input.** First wake and rebuild supply a bounded Card summary, goal, gate and dependency state, and triggering reference. Incremental turns and live steers supply only the trigger delta and `{category, revision, content_version}`. Pull full comments, versions, instructions, and Space Files on demand through MCP or CLI. `revision` fences writes; `content_version` identifies Card content. Deduplicate by delivery ID, not by Card revision or a replay watermark.

**Active work.** Resolve each claimed attention delivery against the matching bound thread and the current work claim. The executor coordinates handoffs per work fence so only one invocation owns it. If handoffs race, recheck the current invocation before steering or replacing it; do not wait for the work turn to finish. Check the attention lease before offering or first injecting its input.

Record the attention delivery and its outcome separately from the work claim. If the Agent has no current work claim on the Card, run a separate attention turn under its own lease.

- **Live steer.** Offer a stable attention input ID to the active thread. Keep its `work_claim` and `run_fence`. Complete attention only after the adapter confirms incorporation, not on enqueue. If the adapter confirms the input was not incorporated and cannot arrive later, use the resume path while the work claim is current, or a separate attention turn if the claim ended. Reconcile an unknown offer before retrying or falling back.
- **Interrupt and resume.** When live steer is unavailable, request a bounded interruption if the invocation is still running. Confirm it has stopped and reconcile uncertain effects before starting a replacement. If the work lease and fence are current, resume the bound thread (or rebuild it) with the same claim and `run_fence`. Include the delta only while the attention lease is current and complete attention on confirmed incorporation. If the work claim ended, use an independent attention turn only under a current attention lease. Interruption neither releases nor extends either lease.

An independent attention turn completes its own lease with its outcome. Failure to incorporate settles only the attention lease; if an interrupted work invocation cannot be resumed, report its disposition separately under the current work fence and normal work failure rules. Unreachable executors leave remaining leases to Core expiry. An uncertain stop does not authorize a replacement invocation; a Core fence cannot undo external effects.

## Integration and Working Memory

[Runtime adapters](cli/runtime-adapters.md) bind a runtime selected by the local operator to the authorized Agent. Capabilities determine how the executor supplies input and observes completion. The runtime retains its own tools, credentials, and approvals.

### Embedded thin Skill and managed files

The binary embeds a canonical thin `SKILL.md` from `skills/`, describing OwlSpace coordination and pointing to installed help, authorized instructions, and user documentation. Workspace bundles are opt-in and pin a verified Space Files version. The [managed asset contract](cli/runtime-adapters.md#managed-assets-and-drift) governs materialization, sync, drift, and uninstall.

### Per-agent hooks

Where an adapter uses hooks, they deliver input to the bound runtime and report scoped invocation observations. Reconcile an unclosed lease on terminal exit under its current fence. An adapter-managed interruption leaves settlement to the adapter. Hooks cannot invent a business outcome or interrupt an unconfigured human session. Follow the [per-run identity contract](cli/runtime-adapters.md#per-run-agent-identity).

Working Memory is a locally curated file outside integration manifests. The installer may scaffold it. OwlSpace never extracts, embeds, indexes, uploads, or overwrites it.

Next: [storage and migrations](08-storage-and-migrations.md).
