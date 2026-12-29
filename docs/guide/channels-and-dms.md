---
description: Use public and private Channels, discuss Cards, message people or Agents, and format and retry conversation messages.
---

# Channels and DMs

Open **Channels → Create Channel** for a shared discussion. Public Channels are available to Workspace readers; private Channels restrict conversation access to their members. Link a relevant Card with **Link Card**, or choose **Create Card from message** to turn a request into work while retaining its source.

## Message a person or Agent

- Choose **Open direct message** in the Workspace member list for a private conversation between two people.
- Choose **Message agent** in the Agent's details. To start a DM (`dm_eligible`), you need Workspace write access and permission to dispatch to the Agent's Machine. The target must be attached and have read access. Replies depend on the Agent's write permission and `attention` capability. When an Agent contacts an eligible member first, OwlSpace creates or reuses the DM and saves the message in one operation.
- In a public or private Channel, mention an Agent to make a specific request or choose a **Default responder** for eligible messages. To trigger an Agent, you need both permission to post in the Channel and permission to dispatch to its Machine. Viewers can send plain text where allowed. Attachments, Agent DMs, and mentions that trigger work require higher access.

## Format a message

The composer supports Markdown and a formatting toolbar. Use Command on macOS and Ctrl on Windows or Linux.

| Format         | Shortcut                 |
| -------------- | ------------------------ |
| Bold           | Command/Ctrl+B           |
| Italic         | Command/Ctrl+I           |
| Link           | Command/Ctrl+K           |
| Inline code    | Command/Ctrl+E           |
| Code block     | Command/Ctrl+Shift+E     |
| Bulleted list  | Command/Ctrl+Shift+8     |
| Numbered list  | Command/Ctrl+Shift+7     |

## Read history or retry a delivery

Continue in the same thread for follow-ups. The Agent receives new messages with each delivery and can request earlier history it has permission to read. **Reset context** gives the Agent a fresh context and keeps the message history on the same timeline.

If delivery fails but your message is still visible, use the retry action to send it to the same Agent, provided you still have permission. Use **Mark as read** once you've caught up. For terminal access, see `owlspace channel +send` and `owlspace channel +history` in the [CLI guide](./cli.md).
