# Southbound harness playbooks

Choose a channel supported by the installed harness and qualify its actual tool and completion behavior before unattended dispatch. The daemon starts the selected runtime. All channels use the same [Agent identity, approval, and evidence contract](runtime-adapters.md).

| Harness                                                                                                                                                    | Daemon-managed channel                                     |
| ---------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------- |
| [Claude Code](#claude-code)                                                                                                                                | Headless structured stdio or interactive PTY               |
| [Codex CLI](#codex-cli)                                                                                                                                    | App Server over stdio                                      |
| [a13n Harness UI](#acp-family), [Antigravity](#acp-family), [OpenCode](#acp-family), [Gemini CLI](#acp-family), [Cursor-compatible harnesses](#acp-family) | ACP over stdio                                             |
| [Pi](#pi)                                                                                                                                                  | Native RPC over stdio                                      |
| [OpenClaw](#openclaw)                                                                                                                                      | Daemon-managed Gateway WebSocket or one-shot local command |
| [Generic/custom](#generic-and-custom-drivers)                                                                                                              | Owned `exec`                                               |

## Claude Code

Select `headless-stream` for API-key/provider operation or `interactive-pty` for a qualified local subscription/token login. Both are first-class; suggest one based on the chosen authentication and platform. Use the operator's unmodified binary and official login. The adapter does not collect or proxy provider credentials.

### Headless stream

Use Claude Code's bidirectional stream-JSON command mode. Reapply the installed build's MCP, tool, and non-interactive settings on every launch or native resume. A matching terminal result establishes the native turn disposition; check its error and terminal reason. Treat submission acknowledgments and hooks as separate evidence. Decline permission questions through the supported non-prompting policy and verify stop before reusing an uncertain session.

### Interactive PTY

Start Claude Code in an owned PTY (ConPTY on Windows only where qualified) with a single daemon input writer. Drain output with bounded buffers without parsing or retaining terminal text. Launch or resume the verified session with a short locator for the delivery; do not place Card content or credentials in arguments. Use the first fenced fetch of that delivery through the Agent's tool route as adoption evidence. For follow-ups, use a verified native input channel for that session, or stop and relaunch using exact native resume. Bound startup and input waits. If trust, authentication, or approval requires operator action, stop the owned invocation and report intervention; the daemon never dismisses a prompt blindly.

## Codex CLI

Start `codex app-server` over stdio and complete its initialization handshake. Start or resume the exact thread under the selected directory. Use the matching turn events and documented snapshots for completion and reconciliation. A steer or interrupt acknowledgment alone does not establish incorporation or stop. Decline server requests that need user input or permission using their documented response, and use the native runtime policy configured by the operator.

## ACP family

Negotiate the supported [ACP protocol](https://agentclientprotocol.com/protocol/overview) and capabilities. Set `cwd` and provide the Agent tool configuration through the supported session methods. Verify resume against the exact session. Replayed state and prompt insertion ACKs are not completion evidence; use the matching terminal response or turn events for the negotiated version. Decline interactive requests and verify cancellation and child quiescence separately.

| Harness                     | Channel selection                                                                                                                        |
| --------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------- |
| a13n Harness UI             | Start the unattended ACP session; use native steer only when its incorporation checkpoint is verified.                                   |
| Antigravity                 | Start `agy acp` under the operator's configured policy after local authentication.                                                       |
| OpenCode                    | Start `opencode acp`. If a concurrent prompt is rejected, verify stop before resuming.                                                   |
| Gemini CLI                  | Start `gemini --acp` with an available non-interactive login and verify its tool policy.                                                 |
| Cursor-compatible harnesses | Qualify the installed ACP entry point, exact resume, MCP delivery, and cancellation of native questions before enabling unattended work. |

## Pi

Start `pi --mode rpc`. Confirm exact session ID and path after selecting or switching sessions. Treat a queued `prompt` or `steer` as submission; use scoped settled-turn evidence and verify there are no remaining writers. Clear queued input before aborting. Decline extension UI prompts through the native protocol.

## OpenClaw

Use a daemon-started Gateway where the installed [Gateway protocol](https://docs.openclaw.ai/gateway/protocol) can pin the project, session, stable input ID, and exact run. Use scoped events and state queries to distinguish input receipt, incorporation, and settlement. Abort only the matching run and verify quiescence. A configured one-shot local `openclaw agent` command is a fallback before receipt when verified; it does not live-steer. Verify child activity and use the installed no-prompt policy. Do not send work through platform messaging channels.

## Generic and custom drivers

Qualify the selected executable for unattended input, exact project, the Agent's authenticated tool entry, explicit terminal evidence, and bounded stop. Exercise duplicate delivery, lost acknowledgment, denial, and interrupted work. A successful process exit alone does not establish a committed Card outcome.
