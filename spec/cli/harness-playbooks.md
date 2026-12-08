# Southbound harness playbooks

Start with the table to choose a lane, then check the playbook for the installed version. Attach when the configured server can isolate the run and show its status; otherwise qualify the owned path before accepting work. Every lane uses the same [execution trust](runtime-adapters.md#execution-trust) and [non-blocking clarification](runtime-adapters.md#non-blocking-clarification-and-approval) contract.

| Harness                                                     | Preferred Attach Lane                  | Owned Fallback                                      | Live View & Status                                 | Default `yolo` & Non-Blocking                                                      | Key Caveats                                                     |
| ----------------------------------------------------------- | -------------------------------------- | --------------------------------------------------- | -------------------------------------------------- | ---------------------------------------------------------------------------------- | --------------------------------------------------------------- |
| [a13n Harness UI](#a13n-harness-ui-attached-webui)          | WebUI                                  | ACP `--unattended`                                  | Native WebUI; summary and activity lookup          | Verify the workbench's effective tool policy; no pending decisions                 | Owner credential stays local; preserve run-level MCP identity.  |
| [OpenClaw](#openclaw)                                       | Gateway WS v4                          | `--local`                                           | Native UI; scoped run events and snapshots         | Require effective no-prompt full execution; honor host exec policy                 | Pin physical session and input IDs; cancel the exact run.       |
| [OpenCode](#opencode-attached-service)                      | v2 service                             | ACP v1                                              | Native session link; SSE and active sessions       | Verify scoped allow policy; deny unresolved requests and route questions to Card   | MCP scope is directory × process on the owned profile.          |
| [Codex CLI](#codex-cli)                                     | CLI daemon via explicit local endpoint | App Server stdio                                    | Thread/turn events and typed snapshots             | `approvalPolicy:"never"` and a full execution profile; cancel questions separately | Attach only with per-run isolation; no Desktop socket contract. |
| [Claude Code](#claude-code)                                 | None                                   | Equal `headless-stream` and `interactive-pty` lanes | Stream result, or hooks and `claude agents` status | `bypassPermissions` when allowed; disable/deny interactive questions               | Scoped MCP fetch/ACK proves adoption; no automatic lane switch. |
| [Antigravity](#antigravity)                                 | None qualified                         | `agy acp`                                           | ACP session events and stop evidence               | Verify configured sandbox and no-prompt behavior                                   | Partial vendor conversation API is not an attach lane.          |
| [Gemini CLI](#gemini-cli)                                   | None                                   | `gemini --acp`                                      | ACP updates and scoped stop evidence               | `--approval-mode=yolo` when verified; ACP/headless excludes `ask_user`             | Verify authentication and MCP policy on the installed build.    |
| [Grok Build (formerly Cursor)](#grok-build-formerly-cursor) | None                                   | `cursor-agent acp` after qualification              | ACP; verify question cancellation and resume       | No unattended lane until the pinned fixture passes                                 | No supported arbitrary Desktop attach.                          |
| [Pi](#pi)                                                   | None                                   | Native RPC                                          | RPC state and `agent_settled`                      | Verify tool/extension policy; cancel UI requests                                   | No shared TUI receiver.                                         |
| [Generic/Custom](#generic-and-custom-drivers)               | No standard attach lane                | Loopback, atomic inbox, or owned `exec`             | Adapter's typed evidence                           | Handoff until no-prompt execution and run identity are verified                    | No shell-template input or inferred completion.                 |

## Claude Code

Select the lane at `integrate connect`. Recommend `headless-stream` for API keys, Team API credits, cloud providers, CI, and headless servers. Recommend `interactive-pty` for an explicitly configured local subscription and qualified terminal platform. Both are first-class lanes; qualify the exact binary and platform before admitting work. Use [`--permission-mode bypassPermissions`](https://code.claude.com/docs/en/permissions) for default `yolo` when allowed by managed and local policy. Narrow modes use a qualified native policy or execution boundary; business questions stay non-blocking in every mode. A delivery keeps its selected lane after receipt.

### Headless stream

Run `claude -p --input-format stream-json --output-format stream-json --verbose` over bidirectional stdio. On every cold start and exact `--resume <UUID>`, reapply scoped `--mcp-config`, `--strict-mcp-config` where applicable, `--settings`, permission and non-prompting flags, and the selected tool flags. Resume does not restore those launch flags.

Verify the managed MCP policy permits the OwlSpace helper and that the expected run-scoped tool route is available. Preserve the default `--system-prompt-snapshot` behavior; verify or explicitly enable snapshotting when qualifying older builds or a `--bare` variant.

Do not cold-resume an Agent View session still `running` or `blocked`, including sessions started by `claude --bg` and identified by `claude agents --json`. Do not attach or fork over that session. For structured pipe execution, qualify exit `1` as non-send only when the pinned fixture verifies the active-session refusal occurred before Claude accepted input; an arbitrary exit `1` is not proof.

A matching `type: "result"` closes the foreground turn. Inspect `is_error` even when `subtype` is `success`, and check the terminal reason and permission denials. Input replay ACKs confirm acceptance only. [Hooks](https://code.claude.com/docs/en/hooks) provide secondary evidence: `Stop` can continue a turn, `StopFailure` signals an API failure, and `SessionEnd` can fire on a clear or switch rather than process exit.

Disable self-driven background tasks or verify that no pending task or notification can start another writer before accepting a replacement. On POSIX request `SIGINT` for turn interruption, then escalate to verified owned process-tree stop on timeout. `SIGTERM` can exit without an interrupted-turn `result`; reconcile native stop and business outcome separately.

On versions supporting `--permission-prompts none` (`>=2.1.259`), use it to deny interactive permissions, remove interactive question tools, and cancel MCP elicitation. Where supported (`>=2.1.319`), use `permissions.denyInsteadOfPrompting: true` via a scoped `--settings` override, including the plan-mode transition tools.

Treat permission-denied events as structured refusal, not business outcome. For older supported builds, deny `AskUserQuestion` via `PreToolUse`; a `PermissionRequest` hook returns the documented JSON `deny` decision with `interrupt: true`. Exit code 2 alone is not that decision. Do not use `defer` as the default: it can retain a pending provider continuation and has interactive/concurrency limits. Verify that the chosen policy and hooks do not leave any unresolved interactive request.

The interactive TUI, `-p`, and SDK use the same main-conversation prompt-cache bucket. Per Claude's [cache guidance](https://code.claude.com/docs/en/prompt-caching), the default is one hour on included subscription allowance and five minutes on overage, API-key, or cloud use; versions `>=2.1.242` support `5m` or `1h` via `promptCacheTtl` or `CLAUDE_CODE_PROMPT_CACHE_TTL` where the selected provider permits it. These documented TTLs give no official PTY cache advantage.

The [reported five-hour subscription-quota difference](https://github.com/anthropics/claude-code/issues/97074) is a benchmark question, not a promised advantage of either lane. Use only the operator’s unmodified local `claude` and its official login flow. OwlSpace never collects, stores, proxies, or spoofs Claude.ai subscription credentials or entrypoints. Productized SDK integrations use user API keys or supported third-party providers. Use stable tool definitions and the existing native session; start fresh after isolation change or poisoned state.

### Interactive PTY

On qualified macOS/Linux builds, launch the unmodified native `claude` in an owned PTY and process group. On Windows, enable ConPTY only when the fixture confirms the physical session and Job Object ownership. Drain and discard PTY output with bounded buffers; do not render, parse, or store terminal bytes or read transcript files. One Task Manager owns input. Disable Remote Control for the managed session; do not permit concurrent human typing or multiplexed attach. Claude `--bg` and Agent View are separate supervisors, not sessions this lane can take over while `running` or `blocked`.

Before launch, apply `--settings` with `permissions.denyInsteadOfPrompting: true` (`>=2.1.319`) and `autoContinueAtUsageLimit: false`, `--strict-mcp-config --mcp-config <config>` (`>=2.1.246`), and `--no-chrome`. Check `claude auth status`, using `loginExpiresAt` where available (`>=2.1.318`); a successful auth probe alone does not clear trust or modal risks.

Verify the scoped local MCP sidecar using `tools/list` before starting Claude; qualify that the pinned build makes the required tool available on turn one. A ready sidecar alone does not prove tool exposure inside the harness. Never write `hasTrustDialogAccepted` to `~/.claude.json` or approve a prompt on the operator’s behalf.

After confirming the claim and recording send intent, launch `claude "<locator>"` or `claude -r <UUID> "<locator>"`. Use a short, canonical locator and nonce with no Card content or credentials in argv. The run-scoped MCP helper already checks the exact `delivery_id`, claim, and Agent identity; `UserPromptSubmit` does not unlock it. The Agent's first fenced fetch/ACK is the adoption boundary.

For subsequent turns, prefer the pinned per-session [Inbox Socket](https://code.claude.com/docs/en/cross-session-messaging#the-sessions-inbox-socket) (`CLAUDE_CODE_MESSAGING_SOCKET` plus its `CLAUDE_CODE_MESSAGING_TOKEN`, using AF_UNIX or a Windows named pipe). Keep the token in the protected local handoff and out of logs and argv. Verify that the selected Inbox accepts only the adapter’s input to this managed session; if unrelated peer messages can reach the model, disable the Inbox.

The token is optional on Unix and does not establish exclusive input; `crossSessionInbound: refuse` drops OwlSpace's own Inbox messages too. Treat Inbox acceptance as submission evidence only. If the Inbox cannot meet those requirements, disable it for the managed session. With no verified follow-up path, stop and verify old writers before a new exact-session launch. Never paste into an unverified prompt or replace an uncertain submission.

| Observation                                                            | Meaning and action                                                                                                                                                                                                                                                                                  |
| ---------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `SessionStart`                                                         | Bind the logical session and verify its project; never treat this hook as input readiness.                                                                                                                                                                                                          |
| `UserPromptSubmit` (when available)                                    | Correlate the locator and nonce with the exact session and delivery. Report observed submission only. Hooks may be absent under managed policy; do not persist the prompt.                                                                                                                          |
| `claude agents --json --all` for the exact owned process and session   | Reconcile `busy`, `waiting`, and `idle` with hook evidence. A `waitingFor` permission prompt, input needed, sandbox request, worker request, or dialog open signals intervention. Detect trust, resume-usage, and Keychain modal cases without reading screen bytes. Never approve or type blindly. |
| First fenced OwlSpace MCP fetch/ACK for `delivery_id`                  | Strong adoption only when the call is bound to this session, run helper, and current claim. Exposing or listing tools is not adoption.                                                                                                                                                              |
| `PreToolUse`, `PermissionRequest`, `Stop`, `StopFailure`, `SessionEnd` | Secondary evidence for the exact native invocation. Enforce the non-blocking policy and verify native writers separately. A `Stop` hook or exit zero is not a Card outcome.                                                                                                                         |

Bound startup, submission, and modal waits. Report the next local action on a detected modal, or use `invocation_uncertain` if submission cannot be reconciled. Try owned stop; if quiescence is unverified, reconcile before reusing the session. Committed Core operations through the run-bound MCP entry point establish business outcomes. Use only the operator's official login and unmodified binary; never collect or proxy Claude.ai credentials, spoof entrypoints, or bypass provider restrictions.

## Codex CLI

### Attached CLI daemon

For Codex `0.174.0`, verify `codex app-server daemon version` and opt into the supported explicit endpoint. Prefer its authenticated/owner-local AF_UNIX socket over a proxy. Disable implicit embedded App Server fallback; native Codex Desktop has no supported external attach socket in this profile. Do not mutate global MCP config. Attach only if the installed server can bind the run helper and project to the exact thread and turn; otherwise select owned stdio before admission.

Observe `thread/status/changed` and matching `turn/started` / `turn/completed`. Reconcile with `thread/turns/list` using `itemsView: notLoaded`. Treat `waitingOnApproval` and `waitingOnUserInput` as `ThreadActiveFlag` values that invoke unattended refusal policy, not as terminal states. `TurnStatus` distinguishes `completed`, `interrupted`, `failed`, and `inProgress`. Use scoped `turn/interrupt` without stopping the daemon; terminal evidence still does not prove all writers quiet.

### Owned App Server

Start `codex app-server --listen stdio://`. Exchange one JSON-RPC object per line without a `jsonrpc` header; send `initialize` then `initialized`. Start a thread with `thread/start({cwd, approvalPolicy:"never", sandbox:<effective mode>})` under the selected project and the operator's policy. Use `danger-full-access` for full host execution when allowed, `workspace-write` for a verified workspace boundary, or `read-only` for read-only work. `approvalPolicy:"never"` controls prompts; it does not choose sandbox access.

Resume by `thread/resume({threadId, excludeTurns:true})`; verify the bound project before `turn/start`. Use `turn/steer({threadId, expectedTurnId, input})` for the exact active turn. An ACK or returned turn ID is not incorporation evidence. `turn/interrupt` returning `{}` is not terminal; correlate the subsequent `turn/completed` and verify that native writers are quiet. See the [App Server contract](https://developers.openai.com/codex/app-server/).

`approvalPolicy:"never"` does not eliminate server requests. For `item/tool/requestUserInput`, respond with the protocol's empty answer map (`result.answers = {}`) and route the question or interrupt if needed. Never fabricate an answer. Decline or cancel command/file approvals, return `{permissions:{}, scope:"turn"}` for `item/permissions/requestApproval`, and decline or cancel MCP elicitation with null content. Correlate `serverRequest/resolved` and discard late input for that request. These responses close a protocol exchange; they do not authorize a tool or resolve the Card.

When `[mcp_servers.owlspace]` is process-level, key each bounded App Server pool by `(profile identity, workspace_id, agent_id)` and matching provider auth/home and sandbox policy. Shared provider login does not imply shared OwlSpace identity. Run parallel claims within that pool only if the helper can verify an unambiguous thread-to-run binding; otherwise use one active claim per process. Pool across OwlSpace identities only with a verified native per-thread or per-run tool route that dispatches each call under the exact Agent and lease.

Use `thread/unsubscribe` on inactive threads; do not rely on unload timing for completion or capacity (the documented idle unload is 60 seconds). Include observed OS threads and runtime worker limits such as `TOKIO_WORKER_THREADS` in capacity checks; do not assume a fixed thread count. Configure `[mcp_servers.owlspace]` at the process boundary by default. Version-gate `params.config` overrides (including the `0.154.0` [hang report](https://github.com/openai/codex/issues/45361)); never copy or link `auth.json` across homes. Keep model, tools, and service tier stable for native `SessionDerived` / `previous_response_id` reuse and observe `thread/tokenUsage/updated`.

## ACP family

Negotiate a mutually supported version using the [ACP protocol](https://agentclientprotocol.com/protocol/overview). Pass the full run-scoped `mcpServers` on new and resume where the method supports it; verify `cwd`, credential isolation, and actual MCP delivery. Treat v2 as preview and enable it only for a verified installation. Its MCP transport excludes SSE.

| Version    | Session and foreground terminal evidence                                                                                                                                                                                                                                                             | Cancellation                                                                                                                                                                                                                                         |
| ---------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| v1         | Prefer advertised `session/resume`; `session/load` replays earlier `session/update` events before returning. Ignore replay as evidence about the current input. The matching `session/prompt` response carries terminal `stopReason`.                                                                | On `session/cancel`, respond to pending permission requests with `{outcome:{outcome:"cancelled"}}`. Verify native quiescence separately.                                                                                                             |
| v2 preview | Use `session/resume` with `replayFrom` where needed; no `session/load`. The `{messageId}` prompt response is insertion ACK only, with no fixed ordering relative to updates. Match the current turn’s `session/update.state_update` with `state:"idle"`; a restored idle snapshot is not completion. | The Agent sends `$/cancel_request` for canceled requests. `session/cancel` does not stop independent background tasks; use verified targeted cancellation or session close, and verify background writers are quiet before replacing the invocation. |

In either version, decline a permission request by selecting an advertised reject `optionId`, or cancel when no reject option exists. An option kind is not an ID. Decline or cancel `elicitation/create`; never reply with an approval or fabricated answer.

### a13n Harness UI owned ACP

Run `a13n-harness-ui [--config FILE --data-root ROOT --no-update-check] acp --unattended` on macOS/Linux with ACP v1. Use stdio MCP and `_meta["dev.a13n.harness-ui"].unattendedSafeMcpServers` for explicitly trusted MCP. Pending decisions prevent new runs. Verify live steering via `_a13n/steer` and the matching `_a13n/input_accepted` model checkpoint.

### Antigravity

Use `agy acp` (`>=1.5.0`) with the configured `--sandbox`. Pre-authenticate with `agy acp --login`; client HTTP MCP requires `--process-per-session`. Probe `session/load`, `session/resume`, `session/list`, and `session/close`. Resume does not replay history. Concurrent `session/prompt` can steer; verify incorporation and stdio MCP before enabling.

The vendor conversation API exposes `ANTIGRAVITY_LS_ADDRESS`, CSRF, and `RUN_STATE_*` observations. It lacks the external enrollment and scoped event/abort contract required for attached work.

### OpenCode owned ACP

Use `opencode acp`; the v2 CLI uses ACP wire v1. A concurrent prompt is rejected: cancel, verify stop, then resume. MCP scope is directory × process; do not mix distinct run identities within it. Handle `elicitation/create` when `elicitation.form` is advertised.

### Gemini CLI

Use `gemini --acp` (`>=0.68.0` for load-replay ordering) and probe API-key or eligible Enterprise authentication. Personal Google OAuth sunset was June 18, 2026; do not rely on it for unattended readiness. ACP/headless excludes `ask_user`. `newSession({cwd, mcpServers})` merges local MCP; verify policy, tool exposure, and the [approval mode](https://geminicli.com/docs/get-started/configuration/) on the installed build.

### Grok Build (formerly Cursor)

The owned candidate is `cursor-agent acp`. Keep unattended work disabled until a pinned fixture verifies cold `session/load`, replay filtering, actual MCP delivery, and cancellation of proprietary `cursor/ask_question`. Verify `--help` before passing `--disable-auto-update`. There is no supported arbitrary Desktop attach in this profile.

## a13n Harness UI attached WebUI

Attach to an explicitly configured [Harness UI WebUI](https://a13n.dev/docs/a13n-harness-ui/http-api/) listener (default `127.0.0.1:8765`). Use its Owner Bearer credential with the required Host and Origin checks; this credential controls the local workbench, not OwlSpace. Verify the managed project and workbench policy before admission. `POST /api/threads` creates the dedicated thread and `POST /api/threads/{id}/submit` supplies input; retain the returned `receipt_id`. Inspect `GET /api/operations/{receipt}` and use `POST /api/operations/{receipt}/steer` or `/cancel` only for the owned operation.

Observe `/api/realtime/connect` in `summary` mode plus `POST /api/threads/activity/lookup` for scoped status. Drop text excerpts; the user sees original streaming in WebUI without OwlSpace taking focus. Admission does not prove adoption or durable idempotency; a server restart may lose the receipt. Reconcile the exact thread and operation rather than resubmitting an uncertain prompt. A bare TUI does not open this listener; where permitted, use the owned ACP profile instead.

## OpenCode attached service

For OpenCode `v2.4.5`, verify the running `opencode serve` endpoint with `opencode service status`. Use `POST /api/session` and `POST /api/session/{id}/prompt` for a dedicated session. Use `GET /api/event` SSE plus `GET /api/session/active` for typed observations; filter by exact session and input. Cancel a queued input with `DELETE /api/session/{id}/inbox/{inboxID}` or interrupt the dedicated active session via `POST /api/session/{id}/interrupt` without `resume=true`. Verify no pending or running writer after either operation.

Expose `opencode://session/<id>` only in the local experience; do not transmit native IDs in Board status. Do not use the v1 `/session/status` path or `opencode attach` for this service profile. Fall back to owned `opencode acp` only under the shared topology selection rule.

## Pi

Use owned `pi --mode rpc` JSONL; no official shared TUI receiver is part of this profile; do not assume a third-party `pi-acp` bridge forwards scoped `params.mcpServers`.

Use `new_session` or `switch_session` with the exact `sessionPath` after project validation. Require `data.cancelled == false`, then verify the active session ID and file through `get_state` before sending input. On veto, error, or mismatch, send nothing to the previous session.

`prompt` starts input and `steer` can enqueue it; queue admission does not establish model adoption. Issue `clear_queue` before `abort` to prevent queued work starting afterward. Settle on `agent_settled`, not `agent_end`, and verify residual native writers.

Cancel extension UI requests with `{type:"extension_ui_response", id, cancelled:true}` (use `false` for confirm). Keep explicitly trusted `builtin:mcp` when disabling extensions; verify the run-scoped tool route. `cacheWarming` is a local setting, not a provider TTL. See the [Pi RPC protocol](https://github.com/earendil-works/pi/blob/main/packages/coding-agent/docs/rpc.md).

## OpenClaw

For OpenClaw `v2026.12.4`, use an explicitly configured local resident Gateway WebSocket v4 (default loopback port `18789`). Pair a signed operator client, create or select a session, and pin every existing-session `chat.send` with `{sessionKey, expectedSessionId, idempotencyKey}`. A changed physical session incarnation is a conflict, not permission to retarget. Verify that the Gateway executes in the selected local project. A remote or unverified filesystem uses managed-service or handoff semantics.

Subscribe with `sessions.subscribe` and negotiate `roster-message-bodies-optional` where available. Reconcile `sessions.list` or `sessions.describe` using `hasActiveRun` and `activeRunIds`, then scoped `chat` events and `agent.wait` for the exact run. Drop incidental message bodies.

Where available, `chat.history` with `inputRunIds` still returns `messages` on the wire: extract only `inputReceipts` and `inputConsumptions` correlation metadata and immediately discard `messages` without interpreting, copying, or storing the entries.

`chat-input-custody-v1` is an advertised Gateway capability, not an adoption subscription. `queueMode:"steer"` can start a new turn, and `consumed` alone does not prove adoption by the intended run. Settle steer only when evidence correlates the exact input, session incarnation, and target run. Otherwise keep it pending or unknown, then reconcile or cancel without generating a new input ID.

Abort by exact `chat.abort({sessionKey, sessionId, runId})`; avoid broad `sessions.abort` and deprecated `sessions.steer`. Verify native quiescence separately. Do not use platform IM to send work. See the [Gateway protocol](https://docs.openclaw.ai/gateway/protocol).

Where explicitly configured and verified, fall back to one-shot `openclaw agent --local --json --session-id ID --message-file - --timeout SECONDS`; it does not live-steer. Give the run exclusive state-directory ownership. Never delete a live lock or share the state directory across concurrent one-shot runs. Disable delegation and auto-resume, or verify children independently: `sessions_yield` can leave a subagent running after exit status 75. Hide or deny `ask_user`. For default `yolo`, qualify non-interactive execution under the installed [OpenClaw exec and host policy](https://docs.openclaw.ai/tools/exec-approvals) (`tools.exec.mode: "full"` where supported). For narrower trust, enforce the requested boundary and use `allowlist` or `deny` for host exec, with `ask: "off"` and `askFallback: "deny"` on the host. Set the installed version’s native policy form; do not combine `mode` with its legacy `security`/`ask` fields in the same exec object. Reject plugins that wait for input. Report a required action through the Card or run under the shared policy.

## Generic and custom drivers

Loopback HTTP, atomic inbox, and Custom `exec` default to handoff only. To qualify for unattended work, verify non-interactive operation, the resolved project and who enforces its runtime policy, authenticated claim under the selected Agent, stable-ID non-send or deduplication evidence, and exact stop plus child quiescence. Exercise reconnect, duplicate delivery, lost acceptance response, permission denial, and an interrupted invocation before marking the installation ready. An accepted HTTP request, renamed file, or successful process exit does not by itself establish an authorized work result.
