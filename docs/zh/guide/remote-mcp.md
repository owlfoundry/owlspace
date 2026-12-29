---
description: 通过 Streamable HTTP 接入 Claude Code、Codex、Cursor、Claude Desktop 或 Gemini CLI，并发现有权使用的 OwlSpace 工具。
---

# Remote MCP

::: info OwlSpace Cloud 扩展
`hosted_pages` 工具由 OwlSpace Cloud 提供。下文的内置工具组和连接地址也适用于开源自托管。
:::

通过 Remote MCP，可在自己的客户端里读取卡片、参与会话或管理文件。要让 OwlSpace 唤醒本地运行环境并分派任务，请另外[连接运行环境](./runtimes.md)。

## 通过 HTTPS 连接

在**个人设置 → 访问凭据**中复制 Remote MCP 地址。使用 Streamable HTTP，向 `POST /api/mcp` 发送请求。例如，Cloud 的地址是 `https://owlspace.app/api/mcp`，自托管可以是 `https://work.example.com/api/mcp`。下列命令使用自托管示例地址，请换成你的连接地址。

| 客户端                                                                                                                | 设置方法                                                                                                                                      |
| --------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------- |
| [Claude Code](https://code.claude.com/docs/en/mcp)                                                                    | 运行 `claude mcp add --transport http owlspace https://work.example.com/api/mcp`，再用 `/mcp` 登录。                                          |
| [Codex](https://developers.openai.com/codex/mcp)                                                                      | 运行 `codex mcp add owlspace --url https://work.example.com/api/mcp`，再运行 `codex mcp login owlspace`。                                     |
| [Cursor](https://cursor.com/guides/coding-agent-mcp)                                                                  | 将下列 JSON 条目加入 `.cursor/mcp.json`，按提示连接。                                                                                         |
| [Claude Desktop](https://support.claude.com/en/articles/11175166-get-started-with-custom-connectors-using-remote-mcp) | 添加自定义远程连接器，粘贴完整 URL。选择 OAuth，或选择通过 `Authorization: Bearer` 发送 API 密钥。Anthropic 的服务需要能够访问该 HTTPS 地址。 |
| [Gemini CLI](https://geminicli.com/docs/tools/mcp-server/)                                                            | 运行 `gemini mcp add --transport http owlspace https://work.example.com/api/mcp`，再用 `/mcp auth owlspace` 登录。                            |

```json
{
  "mcpServers": {
    "owlspace": { "url": "https://work.example.com/api/mcp" }
  }
}
```

## 授权客户端

**OAuth 2.1**：从客户端发起连接，按提示进入浏览器。确认客户端、组织和所选工作区，再授予读写权限。OAuth 的 scope 为 `mcp`，实际访问范围以授权时的选择为准。如果客户端只用于生成报表，可以先授予读取权限。

**固定密钥**：在**访问凭据**中选择**创建凭据 → MCP API 密钥**。固定密钥是仅用于 `mcp_only` 的受限个人访问令牌（PAT）。选择允许的工作区和操作，并按需设置到期时间。将密钥存到客户端的密钥配置中，通过 `Authorization: Bearer <token>` 请求头发送。Codex 可以通过服务端条目的 `bearer_token_env_var` 读取固定密钥。`all` 类型的 Scoped PAT 还可以访问相应的机器 API；只用 MCP 的客户端请选择 `mcp_only`。

两种授权都受调用者当前权限限制；查看者只能授予读取权限。Agent 使用自己的 Agent 凭据。浏览器 Cookie 和单独的机器凭据都不能授权 MCP 调用。

## 先用读取操作验证权限

`tools/list` 固定列出三个入口。下列 JSON 是各入口的输入，并非完整 JSON-RPC 请求。请用实际 ID 和当前修订号替换示例值。

**`discover_tools`**：在工作区中查询指定工具的完整定义。

```json
{
  "workspace_id": "9ed5451c-9bce-43d0-a6e3-806ea89da88e",
  "tools": ["kanban.list_cards"],
  "detail": "full"
}
```

**`call_read_tool`**：列出十张有权访问的卡片。

```json
{
  "tool": "kanban.list_cards",
  "workspace_id": "9ed5451c-9bce-43d0-a6e3-806ea89da88e",
  "arguments": { "limit": 10 }
}
```

**`call_write_tool`**：用读取到的卡片修订号和本次操作的固定幂等键发布评论。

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
    Client[MCP 客户端] -->|OAuth 登录或受限密钥| Auth[Bearer 凭据]
    Auth --> Endpoint[POST /api/mcp]
    Endpoint --> Discover[discover_tools]
    Endpoint --> Read[call_read_tool]
    Endpoint --> Write[call_write_tool]
    Discover --> Scope[当前权限与工作区]
    Read --> Scope
    Write --> Scope
```

## 查找工具组与 Skills

| 工具组       | 适用范围                                                   |
| ------------ | ---------------------------------------------------------- |
| `identity`   | 调用者身份和可访问的工作区                                 |
| `directory`  | 查询用户和 Agent                                           |
| `kanban`     | 看板、列、卡片、依赖、视图与人工决策                       |
| `channels`   | 频道、消息、私信与会话操作                                 |
| `inbox`      | 查看和处理人类用户的收件箱                                 |
| `context`    | 指令和记忆                                                 |
| `skills`     | 列出并读取 Skill 包                                        |
| `files`      | Space Files 与聊天附件操作                                 |
| `automation` | 定时计划、事件触发器、运行记录及 `automation.agent_notify` |
| `connectors` | 查找并调用外部工具                                         |

内置目录在这十个工具组中共提供 111 个目标工具。发现结果仅包含当前凭据在所选工作区可见的目标。OwlSpace Cloud 另提供 `hosted_pages` 工具。完整接口参见[传输与工具协议](https://github.com/owlfoundry/owlspace/blob/main/spec/09-http-ws-cli-and-mcp-contracts.md#server-side-remote-mcp)。

支持 [SEP-2640](https://modelcontextprotocol.io/seps/2640-skills-extension) 的客户端可用 `skills/list`、`skills/get` 和 `resources/read` 加载有权访问的 `SKILL.md` 和配套资源。其他客户端可以使用 `skills` 工具组。无法访问时，按[故障排查](./troubleshooting.md)检查工作区和凭据。
