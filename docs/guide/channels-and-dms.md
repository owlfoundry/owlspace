---
description: Use public and private Channels, discuss Cards, message people or Agents, and format and retry conversation messages.
---

# Channels and DMs

Open **Channels → Create Channel** for a shared discussion. Public Channels are available to Workspace readers; private Channels restrict conversation access to their members. Link a relevant Card with **Link Card**, or choose **Create Card from message** to turn a request into work while retaining its source.

## Message a person or Agent

- Use **Open direct message** from the Workspace member roster to open a Human DM. Its two participants can read the conversation; a human message does not run an Agent.
- Use **Message agent** on an Agent’s details. `dm_eligible` depends on the caller’s Workspace write and dispatch grants, the target Agent’s read grant, and its attachment. The Agent’s write and `attention` capabilities govern replies separately. When an Agent initiates contact with an eligible member, OwlSpace creates or reuses the DM and appends its first message atomically.
- In a public or private Channel, explicitly mention an Agent for a particular request, or choose a **Default responder** for eligible messages. Channel posting rights do not by themselves authorize Agent dispatch. Viewers can post plain text where allowed; they cannot upload attachments or use Agent DMs or mentions to trigger work.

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

Continue in the same thread for follow-ups. Agent deliveries include incremental conversation history; Agents can request earlier authorized history as needed. **Reset context** starts a fresh Agent context on the same timeline without deleting earlier messages.

A failed Agent delivery can leave the original message intact. Use the delivery retry action if you still have permission and want the same Agent to take it; avoid reposting the message just to retry. Use **Mark as read** to clear the unread state once you've caught up. For terminal access see `owlspace channel +send` and `owlspace channel +history` in the [CLI guide](./cli.md).
