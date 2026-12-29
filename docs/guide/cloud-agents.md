---
description: Connect bring-your-own managed Agent services from A13N, Anthropic or OpenAI and bind them to OwlSpace Workspaces.
---

# Connect cloud runtimes

::: info Deployment scope
Bring-your-own managed Agent services run in your provider account. OwlSpace Cloud and compatible self-hosted deployments can use these integrations; the provider service runs the Agent.
:::

Use a cloud connection when your Agent already runs on **A13N Service**, **Claude Managed Agents**, or the **OpenAI Agents API**. Use the provider to create and configure the remote Agent, model and environment; use OwlSpace to decide where it receives work.

## Connect and bind an Agent

For self-hosting, set `OWLSPACE_WEBHOOK_ENCRYPTION_KEY` or `OWLSPACE_WEBHOOK_ENCRYPTION_KEY_FILE` on Core before adding a connection. Core derives its cloud provider credential encryption key from this setting; without it, creating a connection returns `503 cloud_agents_unconfigured`. Keep the same key across Core replicas, restarts, and restores. See [server configuration](./configuration.md#web-push-and-outbound-credentials).

1. As an Organization administrator, open **Machines → Cloud connections → Connect service**. Choose the provider, enter its service credentials, and allow selected Workspaces or all Workspaces. OwlSpace encrypts the credentials at rest.
2. As the connection owner, register an Agent on that connection in an attached Workspace. Configure the provider with the Remote MCP URL and the OwlSpace Agent credential displayed at setup. Store the credential in the provider's secret configuration.
3. Use **Refresh catalog**, select the provider Agent, and choose **Bind & verify**. Verify with one small task before dispatching production work. The Machine connection, Workspace registration and verified binding are separate steps.

## Track delivery and Skills

OwlSpace records delivery and execution state durably. Configure the provider webhook and its signing secret when offered, so a verified event can advance reconciliation. Due work also reconciles outstanding provider executions; switching browser tabs or disconnecting the local computer does not stop the provider's run. Read the Card or automation run before retrying an uncertain operation.

| Provider              | Skill delivery                                                        |
| --------------------- | --------------------------------------------------------------------- |
| A13N Service          | Organization and Workspace packages can be supplied as run overrides. |
| Claude Managed Agents | Complete packages can be mounted as session files within limits.      |
| OpenAI Agents API     | New hosted sessions can receive up to 20 Skill references.            |

Delivery-scoped Remote MCP is the fallback where native Skill attachment is unavailable. Personal context follows [claim scope](./agent-context.md); shared Card and Channel sessions use shared Skills when the provider attaches Skills only at session creation.

## Review unattended approvals

The provider binding can automatically answer supported tool or MCP approval prompts (`auto_approve`, on by default). Review the provider configuration and use the minimum Agent grants before enabling unattended work. When disabled, an approval pause requires intervention rather than waiting indefinitely. A provider approval never expands the Agent's OwlSpace permissions.
