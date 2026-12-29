---
description: Connect Claude Code, Codex, Cursor, Claude Desktop or Gemini CLI over Streamable HTTP and discover authorized OwlSpace tools.
---

# Remote MCP

::: info OwlSpace Cloud extension
The `hosted_pages` tools are available on OwlSpace Cloud. The built-in tool groups and endpoint below also apply to open-source self-hosting.
:::

Use Remote MCP to read Cards, post in conversations, or manage files from your own client. For OwlSpace to wake a local runtime and assign it work, [connect that runtime](./runtimes.md) separately.

## Connect over HTTPS

In **Personal settings → Credentials**, copy the Remote MCP URL. Use Streamable HTTP at `POST /api/mcp`, for example `https://owlspace.app/api/mcp` on Cloud or `https://work.example.com/api/mcp` on your own server. The command snippets use the self-hosted example; substitute your endpoint.

| Client                                                                                                                | Setup                                                                                                                                                                            |
| --------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| [Claude Code](https://code.claude.com/docs/en/mcp)                                                                    | Run `claude mcp add --transport http owlspace https://work.example.com/api/mcp`; use `/mcp` to sign in.                                                                          |
| [Codex](https://developers.openai.com/codex/mcp)                                                                      | Run `codex mcp add owlspace --url https://work.example.com/api/mcp`, then `codex mcp login owlspace`.                                                                            |
| [Cursor](https://cursor.com/guides/coding-agent-mcp)                                                                  | Add the JSON entry below to `.cursor/mcp.json`; connect when prompted.                                                                                                           |
| [Claude Desktop](https://support.claude.com/en/articles/11175166-get-started-with-custom-connectors-using-remote-mcp) | Add a custom remote connector and paste the exact URL. Select OAuth or an API key sent as `Authorization: Bearer`. Anthropic's service must be able to reach the HTTPS endpoint. |
| [Gemini CLI](https://geminicli.com/docs/tools/mcp-server/)                                                            | Run `gemini mcp add --transport http owlspace https://work.example.com/api/mcp`; use `/mcp auth owlspace` to sign in.                                                            |

```json
{
  "mcpServers": {
    "owlspace": { "url": "https://work.example.com/api/mcp" }
  }
}
```

## Authorize the client

**OAuth 2.1:** Start in the client and follow the browser redirect. Confirm the client, Organization and Workspace selection and grant read or write access. The OAuth scope is `mcp`; the consent selections govern actual access. Start with read access for a reporting client.

**Fixed key:** Select **Create credential → MCP API key** in **Credentials**. The fixed key is a scoped personal access token (PAT) on the `mcp_only` surface. Select Workspaces and actions, and add an expiry if appropriate. Store the key in client secret settings and send `Authorization: Bearer <token>`. Codex can read a fixed token via `bearer_token_env_var` in its server configuration. An `all` scoped PAT can also authorize eligible Machine API operations; use `mcp_only` for a client that only needs MCP.

Both grants are bounded by the caller's current authority; Viewers can delegate reads only. Agents authenticate using their Agent Credential. A browser cookie or a bare Machine Credential cannot authorize MCP.

## Verify access with a read

`tools/list` always exposes three entry points. The JSON below shows each entry point's input, not the surrounding JSON-RPC envelope. Replace sample IDs and the revision with current values.

**`discover_tools`:** Request the full schema for a named target in a Workspace.

```json
{
  "workspace_id": "9ed5451c-9bce-43d0-a6e3-806ea89da88e",
  "tools": ["kanban.list_cards"],
  "detail": "full"
}
```

**`call_read_tool`:** List ten accessible Cards.

```json
{
  "tool": "kanban.list_cards",
  "workspace_id": "9ed5451c-9bce-43d0-a6e3-806ea89da88e",
  "arguments": { "limit": 10 }
}
```

**`call_write_tool`:** Add a comment using the observed Card revision and a stable idempotency key for this operation.

```json
{
  "tool": "kanban.add_card_comment",
  "workspace_id": "9ed5451c-9bce-43d0-a6e3-806ea89da88e",
  "arguments": {
    "card_id": "15eff21c-a6af-43fa-af1c-0db3a54e6e9e",
    "expected_revision": 7,
    "body": "Draft is ready for review.",
    "idempotency_key": "brief-review-comment-1"
  }
}
```

```mermaid
flowchart LR
    Client[MCP client] -->|OAuth sign-in or scoped key| Auth[Bearer credential]
    Auth --> Endpoint[POST /api/mcp]
    Endpoint --> Discover[discover_tools]
    Endpoint --> Read[call_read_tool]
    Endpoint --> Write[call_write_tool]
    Discover --> Scope[Current authority and Workspace]
    Read --> Scope
    Write --> Scope
```

## Browse tool groups and Skills

| Group        | What it covers                                                       |
| ------------ | -------------------------------------------------------------------- |
| `identity`   | Caller and accessible Workspaces                                     |
| `directory`  | Human and Agent lookups                                              |
| `kanban`     | Boards, Columns, Cards, dependencies, views and gates                |
| `channels`   | Channels, messages, DMs and discussion actions                       |
| `inbox`      | Human inbox listing and triage                                       |
| `context`    | Instructions and Memory                                              |
| `skills`     | List and read Skill packages                                         |
| `files`      | Space Files and Chat File operations                                 |
| `automation` | Schedules, event triggers, run history and `automation.agent_notify` |
| `connectors` | Discover and call external tools                                     |

The built-in catalog has 111 target tools across these ten groups. Discovery returns only targets visible to your credential and Workspaces. OwlSpace Cloud adds `hosted_pages` targets. Check the [transport and tool contract](https://github.com/owlfoundry/owlspace/blob/main/spec/09-http-ws-cli-and-mcp-contracts.md#server-side-remote-mcp) for the full interface.

[SEP-2640](https://modelcontextprotocol.io/seps/2640-skills-extension) clients can use `skills/list`, `skills/get` and `resources/read` to load an authorized `SKILL.md` and its supporting resources. Other clients can use the `skills` tool group. If access fails, check the selected Workspace and credential in [troubleshooting](./troubleshooting.md).
