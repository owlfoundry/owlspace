# Runtime adapters

An adapter runs the selected harness and translates its native signals into evidence for OwlSpace. It prefers a qualified local shared server, otherwise it can launch an owned process. In either lane, the run gets one project, one execution policy, and one Agent identity.

## Attached and owned execution

For `auto`, prefer an explicitly configured and qualified **Attached Shared Server**. Use an authorized **Owned Subprocess** fallback only if no shared endpoint is configured or its absence is confirmed before accepting a receipt. Authentication, capability, policy, and identity mismatches require repair or explicit selection; they are not silent fallback. Pin topology and target with the receipt. Never switch topology after durable receipt or during an active run. Reconcile the exact old input and native state before authorizing a fresh delivery through another topology.

| Topology               | Qualification and ownership                                                                                                                                                                                                                                                                                                                                         |
| ---------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Attached Shared Server | Authenticate the configured local socket or loopback endpoint. Verify namespace, server and session incarnation, `(profile, workspace_id, agent_id)`, project identity, per-run tool authorization, and scoped cancellation. Create a dedicated OwlSpace-managed session the operator can view in the native app. The Task Manager does not own the server process. |
| Owned Subprocess       | Launch the configured runtime in the verified directory using the runtime's supported protocol. Scope any reusable process to the profile, Workspace, Agent, provider authentication, and policy. Isolate each run if the helper cannot independently bind concurrent invocations. Own only the process tree created for this purpose.                              |

Give OwlSpace its own native session and leave existing user sessions alone. The operator can watch in the native app; watching needs no input. Use scoped native events to distinguish OwlSpace input from external input. On external input in the managed session, record `external_activity`, revoke the run helper, and yield without aborting the human turn. Reconcile only the OwlSpace invocation; a human turn cannot settle it. Resume managed input only once the session is reconciled. An unqualified shared endpoint may be used only for non-executing handoff or an explicitly verified restricted mode; it cannot advertise unattended `work`.

Observe shared sessions via typed, scoped subscription and snapshot with replay or a cursor. If no replay is available, subscribe then reconcile the snapshot and exact invocation; detect gaps and resets. While an invocation is active or unknown, use bounded status queries when subscription evidence is incomplete. Authenticate again after reconnect, verify incarnation, discard stale observations, and reconcile stable input/run IDs. A changed server incarnation invokes the [fresh-context rule](../07-daemon-and-agent-integrations.md#card-thread-binding-and-active-updates) before further input. A reachable server or a generic session `idle` does not prove that a given input was not accepted or that all its writers stopped. Prefer state-only projections; discard incidental messages immediately, without parsing their text, persisting or mirroring it. These are local queries, not idle Core polling.

## Protocol tiers and evidence

`discover` reads supported installations and reports their version, entry point, and verified capabilities without launching a session or changing configuration. `connect` previews the selected profile, Workspace, Agent, topology, project support, and file edits before [pairing](../09-http-ws-cli-and-mcp-contracts.md#machine-enrollment-and-agent-pairing). Use a verified native protocol or ACP as specified by the [playbook](harness-playbooks.md). Runtimes supply their own dependencies; OwlSpace itself does not require Node.js.

An adapter reports verified `native_resume`, `live_steer`, `confirmed_stop`, and `per_run_mcp_injection` capabilities for the detected installation. Unverified capabilities are disabled. Renegotiate after adapter or harness changes. `native_resume` identifies and reopens a specific existing thread; it does not establish that a previous input was never sent. `live_steer` requires evidence that the identified input was incorporated into the identified invocation. `confirmed_stop` states the scope it can verify (turn or owned process tree). `per_run_mcp_injection` records whether the adapter can supply the run's tool entry point without persistent config changes.

For custom `exec`, use a locally selected executable, fixed argument vector, working directory, sanitized environment, and a bounded invocation. Deliver the structured envelope through the configured channel. Never interpret a server-supplied command line or shell template; built-in protocol and approval arguments remain adapter-owned. A Custom executable is trusted local configuration, not an argument-filter sandbox.

## Execution trust

`yolo` (`full_auto`) is the default for unattended local runs: the harness can edit and execute without interactive approval. The selected project is the starting directory, not an OS sandbox. Pairing and PWA settings show that the harness can exercise its actual host permissions, including access outside the project when the runtime allows it.

| Setting              | Local execution behavior                                                                                                                 |
| -------------------- | ---------------------------------------------------------------------------------------------------------------------------------------- |
| `yolo` (`full_auto`) | Full normal harness execution without tool approval prompts, subject to operator/host and vendor policy.                                 |
| `workspace_auto`     | Auto-allow reads, writes, and execution under the verified workspace restriction. Deny operations outside that policy without prompting. |
| `read_only`          | Use a verified non-writing runtime mode. Deny local mutations and commands that can escape it.                                           |
| `allowlist`          | Auto-allow only explicitly permitted capabilities and scopes; deny the rest.                                                             |

The Machine Owner sets a Machine default and can narrow individual Agents in the PWA. An Agent override cannot broaden the Machine limit: both restrictions apply, as do any tighter local or vendor limits. Map it to verified native settings or a configured execution boundary. If an installed lane cannot enforce the selected policy or remain non-blocking, report it unavailable for unattended work. Never weaken a restriction or mutate shared global harness configuration to qualify.

Apply changes from the [versioned profile snapshot](profiles-and-daemon.md#binding-reconciliation) without restarting the daemon. Use the applied policy for newly admitted work and recheck before launch or resume. A tightening prevents more managed input under the old policy: stop the exact active invocation and requalify before continuing. Report `stop_unknown` if the old invocation may still run; a settings change cannot revoke external effects already in progress. A loosened policy applies to new runs, not in-place to an active run.

## Per-run Agent identity

The adapter selects the exact Agent identity for the confirmed claim. Built-ins hand off a run-bound tool entry point through a protected local helper channel, scoped to the selected origin, Workspace, Agent, and current lease. The helper presents the Agent Credential to the authorized surface and does not expose its bearer value to the model. An external adapter with its own credential store must validate the explicitly provisioned Agent identity before work. Missing, expired, mismatched, or revoked credentials fail closed; there is no Machine, PAT, different Agent, or ambient credential fallback. Do not allow base-URL overrides to send a credential to a different origin.

Keep daemon and Agent secrets in the protected credential store, and pass only run-scoped helper references. Never put OwlSpace credentials in runtime argv, environment, prompts, global configuration, or diagnostics. Provider login stays with the harness.

`yolo` runs with the OS user's host permissions; a credential store or run-scoped helper does not isolate a same-user process from the host account. Narrow execution trust to reduce tool permissions. Use a separate OS account, container, or VM if you need a host isolation boundary. Core RBAC and credential scope apply in every trust mode. Redact secrets before writing allowlisted diagnostics and discard raw runtime streams; do not mirror transcripts.

## Non-blocking clarification and approval

Do not require human input in the harness to complete an unattended turn. A verified input-only PTY may transport one Task Manager writer; it does not expose a prompt or terminal to the user. Disable interactive question tools where supported; handle structured requests with a bounded cancel or refusal. Protocol pipes carry documented messages only. If a harness or child waits for unsupported input, interrupt or stop the owned invocation under the [stop contract](delivery-and-recovery.md#stop-and-fresh-rebuild). A harness that cannot demonstrate non-interactive behavior is ineligible for unattended work.

Ask business questions through authorized Card operations. Use one focused `non_blocking` comment when safe work can continue or the Agent can hand off; posting a comment does not settle the claim. If an answer is necessary, open one [Blocking Gate](../04-kanban-state-machine-and-handoffs.md#human-notifications-and-gates) and stop the turn. Reconcile the old invocation before reusing its session. A committed gate fences Core work immediately. A gated clarification may comment and settle its own lease without opening a second gate. For non-Card automation use a non-blocking run notice and settle under the automation lease. An unanswered question is not success. If the comment or gate outcome is unknown, reconcile it under the existing fence; do not claim the user received it.

Configure native tool approvals from the selected execution trust. Prompts that still occur under the runtime or vendor policy are immediately declined or canceled, not approved by the adapter. Business questions (`AskUserQuestion`, `item/tool/requestUserInput`, `elicitation/create`, or `ask_user`) follow the Card path in every trust mode. Never fabricate an answer or feed Card replies into an outstanding provider prompt. When local operator setup is necessary, describe the required intervention through the Card or run without including secrets, authentication URLs, or raw tool arguments. Resume through a newly authorized turn after intervention.

## Context and cache efficiency

The [shared executor input and isolation contract](../07-daemon-and-agent-integrations.md#card-thread-binding-and-active-updates) owns summary and delta contents, incorporation, and rebuild. Put the stable Skill and MCP catalog before variable input. Rotate run-bound helper references in the tool transport without changing the model-facing schema.

Measure effectiveness with supported native usage counters without uploading telemetry. A provider cache TTL does not extend local retention, authority, or safe reuse. Never synthesize keepalive prompts, pad input to warm a cache, spoof provider entrypoints, or bypass provider limits.

## Managed assets and drift

`owlspace integrate install|diff|doctor|sync|uninstall` copies only OwlSpace-owned embedded `SKILL.md` files (and optional adapter hook files in OwlSpace-managed locations) as described in [runtime integration](../07-daemon-and-agent-integrations.md#runtime-integration). It never mutates shared global harness configuration or user-owned external directories. Reject escaping paths and unsafe symlinks or reparse points.

A simple drift manifest records only the owned OwlSpace file paths and their SHA-256 digests, storing no secrets or external configuration. Stage replacements within the target root and apply atomically per file. `diff`, integration `doctor`, and `uninstall --dry-run` perform no writes. Leave user-modified files in place when drift is detected; `sync` refreshes only unmodified OwlSpace-owned files, and `uninstall` deletes only still-owned, unmodified OwlSpace files.
