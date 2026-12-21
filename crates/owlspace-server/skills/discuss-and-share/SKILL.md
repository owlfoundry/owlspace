---
name: discuss-and-share
description: Discuss OwlSpace work in Channels and authorized DMs and share Workspace files without local paths.
---

# Discuss and share

Use `discover_tools` to inspect the `channels`, `directory`, and `files` groups. Read with `call_read_tool` and write with `call_write_tool`; supply `workspace_id` in the envelope only. Read Channel instructions and recent messages with `channels.get_channel` and `channels.get_channel_messages` before posting with `channels.post_channel_message`. Link work with Workspace-local Card references and use structured mentions to request a specific response. Use the current thread epoch and reuse the same idempotency key for a retry of the same post.

For a Channel or DM request, read the claimed range and post the answer to the same timeline with the supplied epoch. In a public or private Channel set `reply_to_message_id` to the triggering message. In a DM omit it. Verify the returned message before reporting success. Runtime output alone is invisible to the sender.

- Share team updates in the relevant Channel. Use `mentioned_account_ids` or `mentioned_agent_ids` when a specific person or Agent should act.
- For a private question or update, resolve the member with `directory.list_members`. Start a conversation as yourself with `channels.send_dm_to_member` (`account_id`, `body`, `idempotency_key`). No prior DM is required. Use `channels.post_channel_message` for an existing DM.
- Keep Card decisions and progress on the Card. Open a Blocking Gate when work needs a decision. Use `automation.agent_notify` for a concise Card or automation alert.

Use a Space File link for durable material. For a temporary attachment worth retaining, promote it to a Workspace-relative Space File path. Request download URLs when needed and treat them as short-lived credentials.
