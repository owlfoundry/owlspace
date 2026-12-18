---
name: discuss-and-share
description: Discuss OwlSpace work in Channels and authorized DMs and share Workspace files without local paths.
---

# Discuss and share

Use `discover_tools` to inspect the `channels`, `directory`, and `files` groups. Read with `call_read_tool` and write with `call_write_tool`; supply `workspace_id` in the envelope only. Read Channel instructions and recent messages with `channels.get_channel` and `channels.get_channel_messages` before posting with `channels.post_channel_message`. Link work with Workspace-local Card references and use structured mentions to request a specific response. Use the current thread epoch and reuse the same idempotency key for a retry of the same post.

Use a Space File link for durable material. For a temporary attachment worth retaining, promote it to a Workspace-relative Space File path. Request download URLs when needed and treat them as short-lived credentials.
