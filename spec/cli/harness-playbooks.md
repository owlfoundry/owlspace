# Southbound harness playbooks

Choose a channel supported by the installed harness and qualify its actual tool and completion behavior before unattended dispatch. The daemon starts the selected runtime. All channels use the same [Agent identity, approval, and evidence contract](runtime-adapters.md).

| Harness                                                | Daemon-managed channel                                        |
| ------------------------------------------------------ | ------------------------------------------------------------- |
| [Claude Code](#claude-code) (`claude`)                 | Headless structured stdio or interactive PTY                  |
| [Codex CLI](#codex-cli) (`codex`)                      | App Server over stdio                                         |
| [a13n Harness UI](#acp-family) (`a13n-harness-ui`)     | `a13n-harness-ui --no-update-check acp --unattended`          |
| [Antigravity](#acp-family) (`antigravity`)             | `agy acp`                                                     |
| [OpenCode](#acp-family) (`opencode`)                   | `opencode acp`                                                |
| [Gemini CLI](#acp-family) (`gemini`)                   | `gemini --acp`                                                |
| [Cursor](#acp-family) (`cursor`)                       | `cursor-agent acp`                                            |
| [Pi](#pi) (`pi`)                                       | Native RPC over stdio                                         |
| [OpenClaw](#openclaw) (`openclaw`)                     | Daemon-managed Gateway WebSocket or one-shot local command    |
| [Qwen Code](#acp-family) (`qwen-code`)                 | `qwen --acp`                                                  |
| [Kimi Code](#acp-family) (`kimi-code`)                 | `kimi acp`                                                    |
| [CodeBuddy](#acp-family) (`codebuddy`)                 | `codebuddy --acp`                                             |
| [QwenPaw](#acp-family) (`qwenpaw`)                     | `qwenpaw acp`                                                 |
| [Trae](#acp-family) (`trae`)                           | `traecli acp serve`                                           |
| [Qoder](#acp-family) (`qoder`)                         | `qodercn --acp`, then `qodercli --acp` if `qodercn` is absent |
| [MiniMax Code](#acp-family) (`minimax-code`)           | `mcode acp`                                                   |
| [DeepSeek Harness](#acp-family) (`deepseek-harness`)   | `dsh --profile acp`                                           |
| [Grok Build](#acp-family) (`grok-build`)               | `grok agent stdio`                                            |
| [GitHub Copilot](#acp-family) (`copilot`)              | `copilot --acp --stdio`                                       |
| [Kiro](#acp-family) (`kiro`)                           | `kiro-cli acp`                                                |
| [Generic/custom](#generic-and-custom-drivers) (`exec`) | Owned `exec`                                                  |

## Claude Code

Select `headless-stream` for API-key/provider operation or `interactive-pty` for a qualified local subscription/token login. Both are first-class; suggest one based on the chosen authentication and platform. Use the operator's unmodified binary and official login. The adapter does not collect or proxy provider credentials.

### Headless stream

Use Claude Code's bidirectional stream-JSON command mode. Reapply the installed build's MCP, tool, and non-interactive settings on every launch or native resume. A matching terminal result establishes the native turn disposition; check its error and terminal reason. Treat submission acknowledgments and hooks as separate evidence. Decline permission questions through the supported non-prompting policy and verify stop before reusing an uncertain session.

### Interactive PTY

Start Claude Code in an owned PTY (ConPTY on Windows only where qualified) with a single daemon input writer. Drain output with bounded buffers without parsing or retaining terminal text. Launch or resume the verified session with a short locator for the delivery; do not place Card content or credentials in arguments. Use the first fenced fetch of that delivery through the Agent's tool route as adoption evidence. For follow-ups, use a verified native input channel for that session, or stop and relaunch using exact native resume. Bound startup and input waits. If trust, authentication, or approval requires operator action, stop the owned invocation and report intervention; the daemon never dismisses a prompt blindly.

## Codex CLI

Start `codex app-server` over stdio and complete its initialization handshake. Start or resume the exact thread under the selected directory. Use the matching turn events and documented snapshots for completion and reconciliation. A steer or interrupt acknowledgment alone does not establish incorporation or stop. Decline server requests that need user input or permission using their documented response, and use the native runtime policy configured by the operator.

## ACP family

Negotiate [ACP v1](https://agentclientprotocol.com/protocol/overview) over stdio and set `cwd` to the pinned project. Reopen the exact session with `session/resume` when advertised, or use `session/load`. Discard history replay before the load response. Only current-session activity can establish progress, and only the matching `session/prompt` response establishes its terminal disposition. Verify process-tree quiescence separately.

During setup, prompt execution, and cancellation, reply to `session/request_permission` with `cancelled` and `elicitation/create` with `decline`. Return JSON-RPC `-32601` for unsupported client requests, including native question extensions. The turn reports `acp_interactive_request_declined`. Keep the operator's configured approvals and tool policies in effect; the ACP launches in the catalog add no approval bypass flags.

All ACP channels receive the scoped `owlspace` CLI tool entry. Antigravity, OpenCode, Gemini, and Cursor can additionally receive authenticated OwlSpace HTTP MCP configuration when they advertise HTTP support and the deployment advertises its same-origin MCP endpoint. The other ACP channels use the scoped CLI without automatic HTTP MCP credentials.

The a13n Harness UI dialect tags each prompt with a fresh turn ID and its OwlSpace input ID. `_a13n/steer` sends a follow-up to that turn. Only an `_a13n/input_accepted` notification matching its session, turn, and input IDs confirms incorporation. A successful RPC reply alone leaves incorporation unconfirmed; an error, timeout, or disconnect before acceptance leaves it unknown.

Qwen Code, Kimi Code, CodeBuddy, and QwenPaw disable telemetry during both version probes and sessions. CodeBuddy also disables automatic updates and error reporting. Qoder prefers `qodercn` over `qodercli` across `PATH`. A candidate change invalidates the cached qualification and pinned executable identity.

## Pi

Start `pi --mode rpc`. Confirm exact session ID and path after selecting or switching sessions. Treat a queued `prompt` or `steer` as submission; use scoped settled-turn evidence and verify there are no remaining writers. Clear queued input before aborting. Decline extension UI prompts through the native protocol.

## OpenClaw

Use a daemon-started Gateway where the installed [Gateway protocol](https://docs.openclaw.ai/gateway/protocol) can pin the project, session, stable input ID, and exact run. Use scoped events and state queries to distinguish input receipt, incorporation, and settlement. Abort only the matching run and verify quiescence. A configured one-shot local `openclaw agent` command is a fallback before receipt when verified; it does not live-steer. Require an exact fenced delivery fetch within the adapter startup deadline, then wait for the matching terminal document without a runtime timer. Use the installed no-prompt policy. Do not send work through platform messaging channels.

## Generic and custom drivers

Qualify the selected executable for unattended input, exact project, the Agent's authenticated tool entry, explicit terminal evidence, and bounded stop. Exercise duplicate delivery, lost acknowledgment, denial, and interrupted work. A successful process exit alone does not establish a committed Card outcome.
