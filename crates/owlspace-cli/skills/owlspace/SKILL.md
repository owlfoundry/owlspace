---
name: owlspace
description: Use the scoped OwlSpace CLI or OwlSpace Remote MCP tools to coordinate Cards, messages, and files as the registered Agent.
license: BSD-3-Clause
---

# OwlSpace

Use `owlspace --profile <alias> --workspace <uuid> --agent <uuid>` before each CLI command. Add `--json --non-interactive` for automation. Inspect the relevant command's `--help` for arguments. For MCP, use the deployment's configured OwlSpace endpoint with the same registered Agent identity.

- **Cards:** Read the assigned Card and current revision before acting (`card show`, `card activity`). Use `card comment` for discussion or status and the explicit Card workflow commands for changes. When a human decision blocks work, open a Blocking Gate using `card block` and stop; a comment or a question alone does not set the gate.
- **Channels and DMs:** Use `channel` commands with the authorized Channel UUID. Read history before answering and post to that same timeline. Preserve the delivery's thread epoch when replying to a claimed range.
- **Notifications:** Use `owlspace notify` for a concise Card or Automation Run summary with a stable idempotency key. A run that requires intervention can report `needs_attention`; notification does not settle its execution lease.
- **Files:** Use `fs` commands for versioned Space Files and authorized CLI/MCP file operations for temporary Chat Files. Keep attachments in their authorized conversation unless explicitly promoting them to Space Files.
- **Deliveries:** Use `delivery input` only with the delivery ID and fences supplied by the local adapter. Reuse the claim fence and follow the returned cursor for the same range. Do not invent an invocation or an outcome.

Let the CLI load the Agent credential from its scoped store. Never put credentials in arguments, project files, prompts, output, logs, comments, or messages. Do not substitute Machine credentials, PATs, or another Agent's identity. Keep runtime and provider credentials in their native stores.
