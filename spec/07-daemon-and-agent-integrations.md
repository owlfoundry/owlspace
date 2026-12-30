# 07. Daemon and agent integrations

`owlspace-cli` ships one `owlspace` binary on macOS, Linux, and Windows. The same binary enrolls Machines, runs the unified local daemon, controls and reloads it, upgrades itself, operates the API, and installs per-agent adapters. Platform adapters cover user services, credential storage, and data directories. Runtime drivers use portable local process and protocol operations.

## Standalone installation

The [installation contract](cli/installation-and-upgrades.md#installation-and-verification) owns SHA-256 verification and service registration. The [first-task path](cli/README.md#first-task) starts at installation.

## Enrollment, multi-organization profiles, and lifecycle

The [local enrollment contract](cli/profiles-and-daemon.md#enrollment-and-repair) owns profile activation and recovery. Core authorizes [Machine enrollment and Agent registration](09-http-ws-cli-and-mcp-contracts.md#machine-enrollment-and-agent-registration).

| Machine kind      | Runtime boundary                                                                                                       |
| ----------------- | ---------------------------------------------------------------------------------------------------------------------- |
| `local_daemon`    | `owlspace daemon` on a user-controlled machine with local runtime adapters                                             |
| `managed_service` | User-connected cloud service, wrapper-hosted runtime, or external Gateway-connected service using Core delivery fences |

A `managed_service` uses either an external Gateway WS carrier or the exclusive [`ManagedAgentExecutor`](10-pwa-ui-operations-and-tech-stack.md#extension-seams) route registered for its Machine. Every Agent remains a standard Workspace principal scoped to one Workspace attached to its parent Machine. Registration records each Agent's supported delivery purposes on `agents`: `work`, `attention`, and `automation`. Core checks the target's registered support for the delivery purpose at reservation and claim on both Machine kinds. Standard `local_daemon` Agents support all three by default. For each attached Workspace, a Machine declares its registered Agents and available runtimes, one preferred `default_agent_id` in that Workspace, and Markdown scheduling `instructions`. Operators choose a registered Agent explicitly or fall back to that Workspace default, since [dispatch grants](03-identity-permissions-and-privacy.md) authorize the Machine within that Workspace.

A BYOA Flow or coordinator is a standard Agent. Teams guide it with permissions and Markdown `instructions`; it can claim work when registered for `work` and granted that permission. A managed coordinator such as Cloud Flow can register only `automation` and `attention`.

A local daemon multiplexes Organization profiles with separate credentials and state. [Binding reconciliation](cli/profiles-and-daemon.md#binding-reconciliation) governs local carrier discovery and refresh.

Local Agent setup uses a [one-time connection code](09-http-ws-cli-and-mcp-contracts.md#machine-enrollment-and-agent-registration). The enrolled Machine exchanges it for the long-lived Agent Credential and saves that credential in the local store before installing runtime assets.

### Daemon control and config reload

The local daemon exposes [user-private control and profile reload](cli/profiles-and-daemon.md#daemon-and-local-control). A Core revocation fences server-side actions; it does not stop an external process.

## Self-upgrade

The [upgrade contract](cli/installation-and-upgrades.md#self-upgrade-and-migrations) owns update checks, SHA-256 verification, drain, binary replacement, and forward-compatible local config and state migrations.

## Wakeup drivers

Use the [runtime adapter contract](cli/runtime-adapters.md#protocol-tiers-and-evidence) for managed subprocess, app-server, ACP, PTY, and custom `exec` drivers. Both Machine kinds use the same [renewable execution lease](05-event-bus-wakeup-and-loop-guard.md#delivery); execution may continue as long as the executor keeps the claim current. [Local recovery](cli/delivery-and-recovery.md) owns the daemon receipt ledger and runtime reconciliation.

For a local daemon, Core's [delivery input response](09-http-ws-cli-and-mcp-contracts.md#delivery-input) is the server's observation boundary. Any later adapter-specific formatting or budgeting on the Machine leaves those observations unchanged.

## Native thread bindings

Each executor owns its bindings and durable receipt ledger. Within its Machine and Organization it binds `(workspace_id, scope_id, agent_id)` to the selected adapter, exact native thread, and frozen [folder pin](cli/project-workspaces.md). `scope_id` is a typed Card or Channel ID. For Channels and DMs the full binding key is `(workspace_id, channel_id, agent_id, thread_epoch)`. Resume only a matching binding. Rebuild from currently authorized input when the binding is missing or unusable, state is lost, or the adapter, configured runtime identity, or folder pin changes. Harness-native compaction preserves continuity within a thread. Advancing the Channel's epoch starts a fresh native thread without deleting the timeline.

## Card thread binding and active updates

Changing the Card's workflow category alone does not require a new thread.

Verify stop before replaying uncertain input, reusing an unresolved session, or replacing an invocation under the same claim. A new work claim can use a fresh thread when the old one remains unresolved; the old claim is fenced by Core. Reconnect and Card reopen do not transfer the binding or renew a claim. A stateless executor assembles bounded current input for every invocation.

**Input.** First wake and rebuild supply a bounded Card summary, goal, gate and dependency state, and triggering reference. Incremental turns and live steers supply only the trigger delta and `{category, revision}`. Pass the Core-rendered [delivery Instructions XML](09-http-ws-cli-and-mcp-contracts.md#delivery-input) to the runtime as one string when present. Pull full comments, activity, instructions, and Space Files on demand through MCP or CLI. Card `revision` fences Card writes. Deduplicate by delivery ID, not by Card revision or a replay watermark.

**Active work.** Resolve each claimed attention delivery against the matching bound thread and the current work claim. The executor coordinates handoffs per work fence so only one invocation owns it. If handoffs race, recheck the current invocation before steering or replacing it; do not wait for the work turn to finish. Check the attention lease before offering or first injecting its input.

Record the attention delivery and its outcome separately from the work claim. If the Agent has no current work claim on the Card, run a separate attention turn under its own lease.

- **Live steer.** Offer a stable attention input ID to the active thread. Keep its `work_claim` and `run_fence`. Complete attention only after the adapter confirms incorporation, not on enqueue. If the adapter confirms the input was not incorporated and cannot arrive later, use the resume path while the work claim is current, or a separate attention turn if the claim ended. Reconcile an unknown offer before retrying or falling back.
- **Interrupt and resume.** When live steer is unavailable, request a bounded interruption if the invocation is still running. Confirm it has stopped and reconcile uncertain effects before starting a replacement. If the work lease and fence are current, resume the bound thread (or rebuild it) with the same claim and `run_fence`. Include the delta only while the attention lease is current and complete attention on confirmed incorporation. If the work claim ended, use an independent attention turn only under a current attention lease. Interruption neither releases nor extends either lease.

An independent attention turn completes its own lease with its outcome. Failure to incorporate settles only the attention lease; if an interrupted work invocation cannot be resumed, report its disposition separately under the current work fence and normal work failure rules. Unreachable executors leave remaining leases to Core expiry. An uncertain stop does not authorize a replacement invocation; a Core fence cannot undo external effects.

## Channel and DM turns

Use the [incremental Channel input](05-event-bus-wakeup-and-loop-guard.md#channel-and-dm-attention) assembled by Core. The native thread is private to its binding and its `scope_id`; a Channel intake does not grant access to a different Channel, DM, or Card. Read further history only through authorized CLI or MCP operations. Serialize claim, launch, and first input submission or steering per `(workspace_id, channel_id, agent_id)`, including the interval before a new turn starts. Before first input, check the claimed epoch against current Channel state; settle a stale claim without launching or steering. An already active turn can finish after reset, but its thread never receives new-epoch input. Posts to that Channel from the turn carry its claimed epoch. Submit claimed DM ranges in Channel order. Different bindings can use independent runtime capacity.

First-party adapters instruct the Agent to read the claimed range and send a visible answer in the same conversation. Use the scoped CLI or Remote MCP with the claimed epoch, a stable per-answer idempotency key, and the triggering message as the reply parent when present. Verify the committed message before reporting it sent. Provider output and turn completion do not publish messages.

For a matching active Channel or DM turn, prefer verified live steer. Submit a stable input ID and complete the separate attention delivery only when the adapter confirms incorporation. If live steer is unavailable or the active turn uses a previous epoch, keep later input pending without claiming it until the active turn finishes, and coalesce compatible pending DM messages before dispatch. Keep separate Channel triggers. If an attempted steer confirms non-incorporation, allow the active turn to finish and retain the already claimed input for the next turn under its current lease. A Channel or DM wakeup never interrupts its active reply. Reconcile an uncertain offer before replaying its attempt or launching native work, and apply the current claim and authority fences before first input. Settle expired or superseded leases without replaying uncertain effects.

An [explicit human retry](05-event-bus-wakeup-and-loop-guard.md#human-retry) creates a new delivery and claim lifecycle. Use that delivery's own input identity and retain its fixed range across pagination. Recover a lost acknowledgement through reconciliation of the original attempt; use its existing identity and fences until Core confirms the outcome.

The Channel and DM activity projection distinguishes `queued`, `starting`, `running`, and `failed`. Only a current, fresh running observation for the active claim and carrier epoch can show `running`. A fresh transition from `Event::Running` publishes a browser invalidation through the durable status outbox. Failure reasons come from Core's safe public reason codes.

## Runtime integration

[Runtime adapters](cli/runtime-adapters.md) bind a runtime selected by the local operator to the authorized Agent. Capabilities determine how the executor supplies input and observes completion. The runtime retains its own tools, credentials, and approvals. Launch eligibility for a detected, process-owned structured channel does not establish native resume or live steer; those capabilities require matching trial evidence. Each stop uses evidence from that stop attempt.

### Runtime configuration and observation

An Agent's desired runtime configuration stores portable adapter settings in Core. The Machine receives the settings with the [versioned binding snapshot](09-http-ws-cli-and-mcp-contracts.md#fleet-runtime-configuration). The executor resolves settings in order: explicit local override, synced desired value, then auto-detection. A daemon-managed integration does not count as a local override. On owner-bound Local Machines, only the Machine Owner can change or clear the desired harness or channel.

A Machine reports its detected runtime capabilities and the effective configuration and source for its attached Agents. Desired and observed values are independent: a successful write records intent; an observation reports the selected adapter and channel, resolved model and effort overrides, and the Agent's admission threshold for concurrent turns in the shared daemon profile. The threshold counts other Agents' turns and reserves no capacity for the Agent. A native turn supplies separate evidence that a runtime accepted a model or effort override. Executables, arguments, paths, and credentials stay local.

### Runtime accounts and usage

An opted-in local daemon observes the Machine's existing native login sources through supported status or account commands on qualified runtimes selected by attached Agents with active credentials. Discovery is independent of the Agent's current account choice. The daemon checks verified isolated slots separately. Profiles start disabled, and the runtime owns its credential store. Login evidence, quota, and isolated selection are independent. The Machine directory shows current login evidence to the owner while the Machine is online and the evidence is fresh. A failed or ambiguous check leaves the login unknown. A failed Browser refresh suppresses the cached login, usage, and web sign-in availability while retaining the durable registrations.

Several Agents can share a provider subscription or wallet. An Agent receives quota only when the daemon can associate the measurement with its execution source. Each linked Agent sees the same pool observation without division or aggregation. A quota window carries a measured percentage or a typed provider exhaustion signal. Actual monetary balance carries currency; provider credits are separate. Re-sending a sample retains its native observation time. See the [profile controls](cli/profiles-and-daemon.md#runtime-account-management) and [provider support](cli/harness-playbooks.md#runtime-account-support).

The Machine owner can follow the Machine's current login or restrict an Agent to registered isolated slots in an explicit order. Following the Machine preserves the runtime's native launch behavior; the native login can change outside OwlSpace. Selecting the first isolated account grants that slot alone. Additional slots require explicit grants. If the runtime changes provider or the saved restriction has no provider, an explicit selection for the current provider replaces the restriction in one save. Saving the choice to follow the Machine clears the restriction and order. The native source cannot be granted as an isolated slot or used as a fallback. An empty set or missing selection blocks new work. Removing the selected slot does not select another, and quota never rotates accounts.

For an isolated account the daemon uses one native slot for login, read-back, usage, and execution. An unverifiable selection blocks new work. Core and the daemon pin an admitted execution to its recorded account choice and generation. A switch affects new work only; it does not migrate, resume, steer, hand off, or retry earlier work under the new choice. An order-only edit preserves the generation and native session. Runtimes without verified isolation follow the Machine.

A provider key identifies the account integration. The daemon maps it to the canonical harness ID and verifies the selected channel's account support before execution. An opaque slot ID identifies a registration on one Machine; a label is only for display.

An operator can register a locally signed-in slot without a web flow or a quota sample. The daemon verifies the native account binding in a private location, and Core durably registers the opaque slot in order. Unregistering immediately disables local use, preserves native files, and removes the slot from the active directory when Core accepts the report. A replacement receives a new ID and needs an explicit Agent grant.

For remote sign-in, the daemon runs an official device flow in a fresh isolated slot. It keeps credentials locally and reports only the standard user-visible device challenge and typed progress. A fresh native process verifies the signed-in identity before the daemon requests permission to publish. The daemon publishes the isolated directory locally, then reports the verified slot. Core confirms completion and exposes the new slot in one transaction. Private callback, pasted-code, and interactive terminal flows stay local. See the [account operations](09-http-ws-cli-and-mcp-contracts.md#fleet-runtime-accounts) for control and completion fences.

### Embedded thin Skill and managed files

The binary embeds a canonical thin `SKILL.md` from `skills/`, describing OwlSpace coordination and pointing to installed help, authorized instructions, and user documentation. Agents read authorized Workspace, Board, and Channel `instructions` and Space Files directly. The [managed asset contract](cli/runtime-adapters.md#managed-assets-and-drift) governs Skill file copy, SHA-256 drift detection, sync, and uninstall.

### Per-agent hooks

Where an adapter uses hooks, they deliver input to the bound runtime and report scoped invocation observations. Reconcile an unclosed lease on terminal exit under its current fence. An adapter-managed interruption leaves settlement to the adapter. Hooks cannot invent a business outcome or interrupt an unconfigured human session. Follow the [Agent credential contract](cli/runtime-adapters.md#agent-identity).

## BYO cloud managed Agent services

OwlSpace and the provider are independent services. The provider owns Agent authoring, execution, provider resources, and billing. OwlSpace owns coordination and connects to the user's existing provider account; the OSS connection provisions no provider tenants, billing, or AI credits.

One connection creates one [carrierless Machine](03-identity-permissions-and-privacy.md#cloud-managed-service-credentials). The Machine owner [registers an unbound Workspace Agent](09-http-ws-cli-and-mcp-contracts.md#cloud-managed-agent-apis) and configures provider-side Remote MCP with its one-time Agent Credential and MCP URL. The owner then selects **Refresh** to update the read-only catalog and saves and verifies a typed binding to an existing remote Agent. Providers own Agents, prompts, skills, models, environments, connections, and vaults. OwlSpace reads catalog metadata and applies selected references and lightweight runtime overrides; it does not edit or synchronize provider configuration.

An unbound Agent cannot receive deliveries. Binding verification checks the selected Agent and required runtime references against the connection catalog and verifies that the remote Agent can authenticate to OwlSpace Remote MCP as the registered principal. A verified binding supports `work`, `attention`, and `automation` on each provider, subject to the current dispatch and data grants. Refresh updates the selectable catalog, not saved bindings or active invocations. Binding changes advance `binding_revision`; they do not rewrite existing provider contexts.

A Cloud Machine uses `selected_workspaces` for explicit attachments or `all_workspaces` for Organization-wide attachment. Entering `all_workspaces` attaches every active Workspace, and new Workspaces inherit the shared Machine. A Workspace can detach and reattach it without changing the Organization rule. Switching to `selected_workspaces` keeps existing attachments and stops inheritance. Local Machines always require explicit attachments. Group grants and current owner authority govern dispatch for either mode.

### Provider bindings

| Provider            | Connection                                                                                            | Read-only discovery                                                                                                                                       |
| ------------------- | ----------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `a13n_service`      | User-supplied HTTP(S) `base_url` and Workspace Bearer API key (`a13n_...`)                            | Agents and revisions, Environment instances, Environment Templates, Browsers, Memories, and MCP Connections                                               |
| `anthropic_managed` | Anthropic API key, optional `anthropic-workspace-id`, and `anthropic-beta: managed-agents-2026-04-01` | Agents and versions, Environments (`cloud` or `self_hosted`) with a read-only networking and package summary where applicable, and Vaults                 |
| `openai_agents`     | OpenAI project API key and `OpenAI-Beta: agents=v1`                                                   | Saved Agents (display `name` when present, otherwise `id`), Environment Templates, and Vaults. This connector uses the Agents API, not the Responses API. |

All bindings select `remote_agent_id` and have an `auto_approve` boolean (default `true`). Provider-specific binding fields are:

- **A13N Service:** Optional `revision_id`; `environment` selects `agent_default`, `thread_instance(environment_id)`, `run_existing(environment_id)`, `run_fresh(template_id)`, or `run_none`. A thread instance is a primary mount on the remote Thread; per-run modes override only that primary mount for the invocation. The binding can include `extra_environment_mounts`, ordered `browser_ids`, and `memory_mounts`. MCP Connections remain provider-authored.
- **Claude Managed Agents:** Optional `version`, required `environment_id`, `vault_ids`, and optional session `resources` referencing GitHub repositories, files, or memory stores.
- **OpenAI Agents API:** Optional `environment`, either `template` with `environment_template_id` and an optional lightweight override, or `self_hosted`; omission uses the provider default. The binding can include `vault_ids`.

### Durable delivery and reconciliation

The managed executor's `deliver()` persists a delivery intent and records transport acceptance through `receipt()`. It performs no remote HTTP. A `DueJobHook` claims and drives the durable intent: submit, reconcile provider observations, handle approvals, renew the Core heartbeat lease, and settle the fenced delivery. Heartbeat leases bound time without renewal; OwlSpace imposes no fixed total run duration. A provider receipt or generic idle state is not completion. Reconcile the specific submitted turn, entry, or run to a confirmed outcome, and resolve uncertain submissions before retrying them.

The Cloud runtime fits the turn before preparing provider input. It records context observations only for retained Instructions, Memory prefixes, and Memory index entries, in the same transaction as the fenced input for submission.

Provider HTTP runs outside Core transactions. Reconcile using durable provider identifiers and recheck the attempt, lease, and binding fences before committing results or offering new input. Core records `stop_requested_at` atomically with cancellation, reassignment, revocation, or epoch reset that supersedes a live managed invocation. The due job drives the provider stop operation and reconciles its outcome; cancellation cannot undo remote effects. Polling via `observe` is the reliable baseline. [Verified webhooks](09-http-ws-cli-and-mcp-contracts.md#cloud-agent-webhook-ingress) wake immediate reconciliation without acting as completion authority.

For [account suspension](03-identity-permissions-and-privacy.md#account-suspension-and-restoration), the commit removes Core admission and fences existing work even when execution is carrierless. A provider job can request stop and reconcile the result; work already started outside Core can produce effects Core cannot retract. Where carriers exist, schedule `/internal/ws/kick` immediately for the exact pending or open epochs and retry a failed kick after 30 seconds. An open socket or an unconfirmed remote stop does not extend Core authority.

Context reuse is limited to an exact key: Card `(workspace_id, card_id, agent_id, machine_id, binding_revision)`, Channel or DM `(workspace_id, channel_id, agent_id, thread_epoch, machine_id, binding_revision)`, and Automation (one context per run). Respect the [Card handoff](#card-thread-binding-and-active-updates) and [Channel/DM ordering](#channel-and-dm-turns) rules when adapting provider-specific steer and stop behavior. Automation input includes the run anchor and current claim fence for [`automation.agent_notify`](09-http-ws-cli-and-mcp-contracts.md#tools-resources-and-prompts); the provider's Remote MCP configuration supplies the Agent Credential.

### Cloud skill delivery

Cloud driver HTTP requests use a 5-second connection timeout, a 30-second request timeout, and a 16 MiB response bound. Core gives each remote operation up to 45 seconds; an uncertain non-idempotent write follows the provider reconciliation contract. Optional native Skill preparation, including the read snapshot and mapping writes, has a separate 20-second budget and falls back to Remote MCP if it times out. The 90-second worker lease leaves 25 seconds for revalidation and persistence after the two operation budgets.

Delivery Context can include `self`, the authoritative executing Agent, principal, owner, and Machine IDs and names. The daemon omits this identity summary before reducing primary turn input when applying the context budget. Binding snapshots include each Agent name.

Every cloud turn offers the delivery-authorized skill catalog through `DeliveryInput.context.skills` and the configured OwlSpace Remote MCP. `skills.list_skills` and `skills.read_skill` resolve current content under the delivery grant, including eligible Personal Skills on owner-initiated shared turns. Resolve duplicate slugs among eligible packages as Personal > Workspace > Organization before native limits. Native attachments are an optimization; upload failures, compatibility limits, and mid-session edits use Remote MCP. OwlSpace does not edit saved provider Agents or Agent revisions.

| Provider              | Native attachment                                                                                                                                                                                                                        | Personal Skills                                                                                                                         |
| --------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------- |
| OpenAI Agents         | Attach up to 20 skill references to a new hosted session. Retain a template's own skills when present. Self-hosted sessions use Remote MCP.                                                                                              | Attach at session creation only for the owner's DM or Schedule. Shared Card and Channel sessions get Organization and Workspace Skills. |
| A13N Service          | Merge Organization and Workspace Skills into the selected Agent revision's skills for this Run. Pin floating Skill revisions in the Run override. Skip colliding names and use Remote MCP when the Run has no known primary environment. | Personal Skills use per-turn context and Remote MCP. Provider skill packages and Environment storage can outlive a Run.                 |
| Claude Managed Agents | Mount complete packages as session file resources under `/owlspace-skills/<scope>/<slug>/<path>`, visible under `/mnt/session/uploads/owlspace-skills` in the sandbox. Preserve the binding's other session resources.                   | Attach at session creation only for the owner's DM or Schedule. Shared Card and Channel sessions get Organization and Workspace Skills. |

Claude Managed Agents reserves space for the binding’s existing resources before uploading skill files. Only whole packages that fit within the remaining session resource budget are mounted.

### Unattended approvals

With `auto_approve = true`, the due job automatically answers actionable tool or MCP approval requests for that invocation:

| Provider signal                                       | Approval response                                                                                                                                     |
| ----------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------- |
| A13N `waiting` with approval pending                  | `POST /runs/{id}/resume` with the complete `approvals` map and an empty `calls` map; track the returned successor Run ID after the sealed waiting Run |
| Anthropic `requires_action` for `tool_confirmation`   | `user.tool_confirmation`                                                                                                                              |
| OpenAI `required_actions` with `mcp_approval_request` | `agent.session.input.mcp_approval_request_result` with `decision: "approve"`                                                                          |

Approval does not confer additional OwlSpace authority. With `auto_approve = false`, an approval pause settles as requiring intervention rather than waiting indefinitely. Unresolvable client-tool calls (such as a required `custom_tool_result`), missing client calls, and `budget_reached` settle as intervention or failure; the executor does not fabricate tool results.

Next: [storage and migrations](08-storage-and-migrations.md).
