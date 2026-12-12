# Runtime adapters

The daemon starts and owns the configured runtime process tree and translates its native signals into delivery evidence. Use the harness's supported subprocess, app-server, ACP, PTY, or custom `exec` channel. Qualify a supported fallback before accepting a receipt; once accepted, keep the selected channel, Agent, and project pinned. Reconcile an uncertain native input before retrying it.

## Settings and local precedence

Resolve portable Agent runtime settings from explicit local overrides, the desired values in the versioned Machine binding snapshot, and auto-detection, in that order. Keep executable paths, command arguments, working directories, and credentials in local configuration. An empty desired configuration falls through to local selection and detection.

Use the [Machine runtime-state report](../09-http-ws-cli-and-mcp-contracts.md#fleet-runtime-configuration) to publish bounded harness identifiers, available channels, optional versions, and each supplied Agent's effective settings and source. Report the selection actually in use, including a local override when it wins over the synced value.

## Protocol tiers and evidence

`discover` reports detected installations, entry points, versions, and capabilities without launching a session or editing configuration. `connect` previews the profile, Workspace, selected channel, project support, and managed file changes before [registering the Agent](../09-http-ws-cli-and-mcp-contracts.md#machine-enrollment-and-agent-registration). [Harness playbooks](harness-playbooks.md) specify native channels. Harnesses provide their own dependencies; OwlSpace itself does not require Node.js.

Qualify `native_resume`, `live_steer`, and `confirmed_stop` for the detected installation. Resume identifies the exact thread and its project. A live steer needs evidence that its exact input reached the intended invocation. A confirmed stop establishes which invocation and writers are quiescent. Disable unsupported capabilities and requalify when the installation changes.

For custom `exec`, use a locally selected executable, fixed argument vector, resolved working directory, and bounded invocation. Pass the structured input through the configured channel. Never interpret a server-supplied command line or shell template.

## Local execution

Local harnesses run with the OS user's permissions. The selected directory is a working directory, not a security boundary. Use native no-prompt execution for unattended work when permitted by the operator and harness. Honor the runtime's configured approvals, tool policies, and provider login. An installation that cannot execute unattended under those settings is unavailable for unattended dispatch.

## Agent identity

Use the registered Agent's own long-lived credential for authorized CLI or remote MCP calls against the configured deployment. Keep it in the local credential store or the harness's supported credential configuration; redact it from prompts, logs, and diagnostics. A Machine Credential, PAT, or another Agent's credential is not a fallback. Core evaluates scope, current RBAC, revocation, and any operation-specific lease or work fence. The local process shares the user account's host trust boundary; runtime provider credentials stay with the runtime.

## Non-blocking clarification and approval

Unattended turns never wait for human input at the harness. Decline or cancel unsupported native tool-approval and question requests without fabricating an answer. If a harness waits for input, use the [owned stop contract](delivery-and-recovery.md#stop-and-fresh-rebuild).

Use a Card comment for discussion, or open a [Blocking Gate](../04-kanban-state-machine-and-handoffs.md#notifications-and-blocking-gates) and stop the turn when a decision or intervention blocks Card work. Use an ordinary Channel or DM message for conversation. Use [`owlspace notify`](../09-http-ws-cli-and-mcp-contracts.md#agent-notify) for a concise Card or Automation Run summary; a run can flag `needs_attention` and settles separately under its lease. An unanswered question is not success. Reconcile uncertain operation results before retrying.

## Managed assets and drift

`owlspace integrate install|diff|doctor|sync|uninstall` copies only OwlSpace-owned embedded `SKILL.md` files (and optional adapter hook files in OwlSpace-managed locations) as described in [runtime integration](../07-daemon-and-agent-integrations.md#runtime-integration). It never mutates shared global harness configuration or user-owned external directories. Reject escaping paths and unsafe symlinks or reparse points.

A simple drift manifest records only the owned OwlSpace file paths and their SHA-256 digests, storing no secrets or external configuration. Stage replacements within the target root and apply atomically per file. `diff`, integration `doctor`, and `uninstall --dry-run` perform no writes. Leave user-modified files in place when drift is detected; `sync` refreshes only unmodified OwlSpace-owned files, and `uninstall` deletes only still-owned, unmodified OwlSpace files.

[Post-upgrade startup](installation-and-upgrades.md#self-upgrade-and-migrations) automatically runs the same non-destructive `sync` pass over unmodified OwlSpace-owned files and reports drift or sync warnings without blocking startup.
