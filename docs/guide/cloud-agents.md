---
description: Connect managed Agents from A13N, Anthropic, or OpenAI to your OwlSpace Workspaces.
---

# Connect cloud runtimes

On OwlSpace Cloud or a compatible self-hosted instance, you can connect **A13N Service**, **Claude Managed Agents**, or the **OpenAI Agents API**. Your provider runs the Agent in your account. Configure the Agent, model, and environment there, then choose which OwlSpace Workspaces can send it work.

## Connect and bind an Agent

For self-hosting, set `OWLSPACE_WEBHOOK_ENCRYPTION_KEY` or `OWLSPACE_WEBHOOK_ENCRYPTION_KEY_FILE` on Core before adding a connection. Core derives its cloud provider credential encryption key from this setting; without it, creating a connection returns `503 cloud_agents_unconfigured`. Keep the same key across Core replicas, restarts, and restores. See [server configuration](./configuration.md#web-push-and-outbound-credentials).

1. As an Organization administrator, open **Machines → Cloud connections → Connect service**. Choose the provider, enter its service credentials, and allow selected Workspaces or all Workspaces. OwlSpace encrypts the credentials at rest.
2. As the connection owner, register an Agent on that connection in an attached Workspace. Configure the provider with the Remote MCP URL and the OwlSpace Agent credential displayed at setup. Store the credential in the provider's secret configuration.
3. Use **Refresh catalog**, select the provider Agent, and choose **Bind & verify**. Verify with one small task before dispatching production work.

## Track delivery and Skills

OwlSpace saves delivery and execution status. If your provider supports webhooks, configure the webhook and signing secret so verified events can update that status. OwlSpace also checks outstanding runs when scheduled checks come due. The provider continues running the Agent when you switch tabs or disconnect your computer. If the outcome is unclear, check the Card or automation run before retrying.

| Provider              | Skill delivery                                                        |
| --------------------- | --------------------------------------------------------------------- |
| A13N Service          | Organization and Workspace packages can be supplied as run overrides. |
| Claude Managed Agents | Complete packages can be mounted as session files within limits.      |
| OpenAI Agents API     | New hosted sessions can receive up to 20 Skill references.            |

Delivery-scoped Remote MCP is the fallback where native Skill attachment is unavailable. Personal context follows [claim scope](./agent-context.md); shared Card and Channel sessions use shared Skills when the provider attaches Skills only at session creation.

## Review unattended approvals

The provider binding can automatically answer supported tool or MCP approval prompts (`auto_approve`, on by default). Review the provider configuration and use the minimum Agent grants before enabling unattended work. With automatic approval off, OwlSpace flags pauses for human action. The Agent's OwlSpace grants still apply after provider approval.
