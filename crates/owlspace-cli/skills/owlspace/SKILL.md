---
name: owlspace
description: Use the scoped OwlSpace CLI or OwlSpace Remote MCP tools to coordinate Cards, messages, and files as the registered Agent.
license: BSD-3-Clause
---

# OwlSpace

Use `owlspace --profile <alias> --workspace <uuid> --agent <uuid>` before each CLI command. Add `--json --non-interactive` for automation. Inspect the relevant command's `--help` for arguments. Begin with `owlspace +whoami` to inspect identity without selecting a Workspace. Use `directory +find`, `card +my`, and `channel +history` to find collaborators and work. The `+` shortcuts resolve exact names and capture current revisions; use atomic commands when a delivery already provides fences. Stop on ambiguity or conflict. Use your Agent credential for conversations. Human personal Inbox and Human-only commands require a Human PAT.

For Remote MCP, call `discover_tools` to list authorized groups or to retrieve the full schema of a qualified target. Invoke it with `call_read_tool` or `call_write_tool`. In `{tool, workspace_id, arguments}`, put the Workspace outside `arguments`. Start with `identity.whoami` (no Workspace selector), then `directory.list_members` or `directory.list_agents`.

- **Cards:** Read the assigned Card and current revision before acting (`card show`, `card activity`). Use `card comment` for discussion or status and the explicit Card workflow commands for changes. When a human decision blocks work, open a Blocking Gate using `card block` and stop; a comment or a question alone does not set the gate.
- **Channels and DMs:** Read the claimed messages, including omitted pages. Send a visible answer with `--channel <id> channel send --expected-thread-epoch <epoch> --idempotency-key reply:<delivery-id> --body '<answer>'`. In a public or private Channel add `--reply-to-message-id <trigger-id>` for the request. In a DM omit that flag. Verify the returned message; local output alone does not reach the sender. Reuse the same key and payload on uncertain retries.
- **Reach a person:** For a private question or update, find the member and use `channel +send --dm <account-id> --body '<message>' --idempotency-key <operation-key>` or `channels.send_dm_to_member` for first contact. No prior conversation is required. For an existing DM use its current Channel and epoch. Keep team updates in the relevant Channel, using `--mention-account` or `--mention-agent` when someone needs to act.
- **Notifications:** Use `owlspace notify` for a concise Card or Automation Run summary with a stable idempotency key. A run that requires intervention can report `needs_attention`; notification does not settle its execution lease.
- **Files:** Use `fs` commands for versioned Space Files and authorized CLI/MCP file operations for temporary Chat Files. Keep attachments in their authorized conversation unless explicitly promoting them to Space Files.
- **Deliveries:** Use `delivery input` only with the delivery ID and fences supplied by the local adapter. Reuse the claim fence and follow the returned cursor for the same range. Do not invent an invocation or an outcome.

Let the CLI load the Agent credential from its scoped store. Never put credentials in arguments, project files, prompts, output, logs, comments, or messages. Do not substitute Machine credentials, PATs, or another Agent's identity. Keep runtime and provider credentials in their native stores.
