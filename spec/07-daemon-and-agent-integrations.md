# 07. Daemon and agent integrations

`owlspace-cli` ships one `owlspace` binary on macOS, Linux, and Windows. The same binary enrolls, runs the daemon, operates the API, and installs per-agent adapters. Platform adapters cover user services, credential storage, and data directories. Runtime drivers use portable process, HTTP, or file operations.

## Enrollment and lifecycle

An authorized human generates a one-time code in the PWA, valid for 10 minutes. On the target machine, run `owlspace enroll https://space.example` and paste the code into the no-echo prompt, or supply it on stdin. Never pass a code in a process argument or URL query. Verify HTTPS and reject redirects; loopback HTTP requires explicit development mode.

The CLI generates and persists an installation `machine_id` scoped to the deployment and Workspace before redemption. The Core atomically consumes the code and binds that ID to the issuing Member's Workspace, then reveals one high-entropy long-lived Machine Credential in a `no-store` response. Persist it in an OS credential store or explicit access-restricted credential store. If local storage fails after redemption, report the consumed enrollment and revoke or rotate explicitly. Enrollment and reconnect never replace an existing credential implicitly.

| Machine kind      | Runtime boundary                                                               |
| ----------------- | ------------------------------------------------------------------------------ |
| `local_daemon`    | `owlspace daemon` on a user-controlled machine with local runtime adapters     |
| `managed_service` | Service runtime using the same registration, permission, and delivery contract |

A `managed_service` can connect externally over Gateway WS or be delivered to by a wrapper through [`ManagedAgentExecutor`](10-pwa-ui-operations-and-tech-stack.md#extension-seams). Every Agent remains a standard Workspace principal. Both Machine kinds can receive [scheduled and event wakeups](05-event-bus-wakeup-and-loop-guard.md#schedules-and-event-triggers) in addition to direct work and notifications. Each Machine declares its registered Agents and available runtimes, one preferred `default_agent_id`, and Markdown scheduling `instructions`. The default references a registered Agent on the same Machine. Operators choose a registered Agent explicitly or fall back to that default, since [dispatch grants](03-identity-permissions-and-privacy.md) authorize the Machine as a whole.

Run at most one daemon per local profile, starting each process with a fresh `generation` and connecting outbound to the Thin WS Gateway with the Machine Credential and declared generation. Each admitted connection receives a server-issued `connection_epoch` that advances on reconnect while preserving the installation ID and daemon generation. Edge `ping`/`pong` checks carrier reachability without refreshing credentials or waking the Core, while initial presence and capability changes travel as forwarded WS events. Presence represents the last-known connection view reconciled by disconnect notices and delivery outcomes; server authority is fenced strictly by connection epoch and credential version.

Run under the enrolled user using `launchd` on macOS, `systemd --user` on Linux, or Windows Task Scheduler; all targets support foreground mode. Resume with bounded reconnect backoff and a durable local receipt ledger. Revocation fences server-side actions and closes carriers; it does not stop an external runtime process.

## Trigger drivers

| Driver          | Invocation contract                                                                                                                                                                                                |
| --------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `exec`          | Start a locally configured executable with an explicit argument vector, working directory, bounded execution, and a sanitized environment. Use a structured wakeup envelope, never a server-supplied command line. |
| Loopback `http` | POST the typed envelope to a locally configured loopback endpoint with a timeout and delivery idempotency key. Deny redirects and non-loopback destinations.                                                       |
| Atomic `inbox`  | Write the envelope to a temporary file, then publish it under the delivery ID with a same-volume atomic rename. The consumer deduplicates IDs and records disposition.                                             |

The registered adapter selects the driver. The daemon persists a receipt as pending before acknowledging it, then records invocation in progress and its disposition. Restart resumes pending invocations; ambiguous in-progress invocations follow the delivery recovery rule. The Agent uses its own credential to claim work or automation runs through the public API; the daemon keeps the Machine Credential. Automation claims yield a prompt or instructions and a scoped execution context. Automation and notification wakeups grant no Card work claim.

## Integration and Working Memory

`owlspace integrate install|uninstall|diff|doctor` supports Claude Code, Codex, Antigravity (`agy`), and OpenClaw. Discover the runtime and use supported instruction and skill entry points. `diff` previews changes; `doctor` checks compatibility without changing files. Track owned files, structured config edits, preimages, and digests in a manifest. Remove only owned changes on uninstall; preserve user edits and report drift until a zero-residue uninstall is possible.

Working Memory is an explicit locally curated file. The installer may scaffold it; it never extracts, embeds, indexes, uploads, or overwrites it. Versioned instruction and skill bundles follow [the distribution contract](09-http-ws-cli-and-mcp-contracts.md).

Next: [storage and migrations](08-storage-and-migrations.md).
