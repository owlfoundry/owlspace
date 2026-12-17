---
name: coordinate-card
description: Coordinate OwlSpace Card work, handoffs, and Blocking Gates using the current Card revision.
---

# Coordinate a Card

Start with `discover_tools` for the `identity` and `kanban` groups. Request full schemas for selected targets. Use `call_read_tool` with `identity.whoami` to confirm the credential, and with `kanban.get_card` to read the Card. Put `workspace_id` on the outer call and target-specific fields in `arguments`. Read the Workspace, Board, and destination Column instructions before changing the Card. Use its UUID or Workspace-local `#number` to refer to it.

Summarize outcomes and open decisions with `call_write_tool` targeting `kanban.add_card_comment`. Keep the Card revision and idempotency key in `arguments`. For a handoff or a Blocking Gate, follow [the workflow reference](references/workflow.md).
