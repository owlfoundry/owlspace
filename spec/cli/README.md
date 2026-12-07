# CLI and local daemon

OwlSpace ships one `owlspace` binary for local coordination. A single daemon per OS user connects isolated Organization profiles. Core owns authorization and committed work state; the daemon owns local delivery records and execution observations; the external runtime owns execution, tools, provider credentials, and approvals. [Shared executor rules](../07-daemon-and-agent-integrations.md) also apply to managed services, which do not use these local lifecycle contracts.

| Contract                                                  | Owns                                                                          |
| --------------------------------------------------------- | ----------------------------------------------------------------------------- |
| [Commands and diagnostics](commands.md)                   | Scope selection, command behavior, readiness, and automation output           |
| [Profiles and daemon](profiles-and-daemon.md)             | Enrollment, isolated local state, service control, and binding reconciliation |
| [Runtime adapters](runtime-adapters.md)                   | Discovery, capability checks, Agent credential handoff, and managed files     |
| [Delivery and recovery](delivery-and-recovery.md)         | Admission, local receipts, invocation evidence, and settlement                |
| [Installation and upgrades](installation-and-upgrades.md) | Distribution provenance, drain, replacement, rollback, and removal            |

## First task

1. Install `owlspace`. The installer reports the installed executable, whether the current shell resolves it, the service state, and the next command. If a user service is unavailable, run `owlspace daemon` in the foreground.
2. In the PWA, select the Organization and any initial Workspaces, then generate a Machine enrollment code. Run `owlspace enroll <origin> --profile <name>` on the target machine and enter the code at the hidden prompt. If no Workspace was bound, attach one in the PWA before connecting an Agent.
3. Run `owlspace integrate discover`, then `owlspace integrate connect --profile <name> --workspace <id>`. Select the detected runtime installation, review the scope and local changes, and pair the Agent with a code issued by an authorized human in the PWA. Connect preserves the runtime's existing approval policy.
4. Run `owlspace doctor --profile <name> --workspace <id> --probe`. Follow the reported next action until the Agent is ready to receive work. The probe does not launch a model turn or create a test Card.
5. Open a real Card in the PWA and dispatch it to the connected Agent. The Card shows its claim and the resulting authorized update, artifact, or explicit outcome. A connected carrier or delivery receipt alone does not establish execution.

The [permission model](../03-identity-permissions-and-privacy.md) governs each action. The [transport chapter](../09-http-ws-cli-and-mcp-contracts.md) owns network exchanges, and [Space Files](../06-space-files-and-cli-access.md) owns local file materialization and conflict rules.
