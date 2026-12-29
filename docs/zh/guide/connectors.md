---
description: 为 OwlSpace Agent 接入外部 MCP 和 Composio 工具，管理授权和工具目录，并处理结果不确定的调用。
---

# 连接器

用连接器可以从 OwlSpace 调用外部服务。例如，接入 Linear 后，Agent 可以在更新卡片前先核对原始工单。若要让外部客户端访问 OwlSpace，请使用 [Remote MCP](./remote-mcp.md)。

## 添加连接器并授权

1. 在组织、工作区或个人设置中打开**连接器 → 添加连接器**。选择能满足任务的最小范围。
2. 对于 **Remote MCP**，填写服务商的 Streamable HTTP URL，选择无身份验证（`none`）、Bearer（`bearer`）、自定义请求头（`custom_headers`）或 OAuth（`oauth2`）。选择预设后会自动填入默认值：GitHub 使用 Bearer，Linear 和 Notion 使用 OAuth。需要 OAuth 时，选**连接**完成授权。
3. 对于 **Composio**，先由组织管理员设置组织的 Composio API 密钥。选择支持的工具包，按提示完成 Composio 绑定，检查连接后再使用。Composio 是外部服务；OwlSpace Core 提供连接器驱动。
4. 授权变更或服务商新增工具后，用**刷新**更新目录。在缓存目录中查看所需工具及其参数定义。

## 选择使用范围

组织连接器可由获准的工作区共享，工作区连接器仅供本工作区使用，个人连接器归所有者使用。五个 `connectors.*` 代理工具都需要当前工作区的写入权限，查询目录也一样。Agent 使用个人连接器时，必须已为该连接器的所有者认领符合条件的任务，并用 `--delivery` 指定这次仍然有效的投递。仅凭机器凭据无法调用上游工具。

管理员可以按范围限制连接器数量。CLI 和 MCP 分页显示工具目录，每页最多 50 项。Core 限制上游请求的耗时和数据大小。要查看上游新增的工具，请先刷新目录。

## 通过 CLI 或 MCP 查找和调用工具

```sh
owlspace connectors list
owlspace connectors discover "search"
owlspace connectors describe --scope workspace --connector CONNECTOR_SLUG --tool TOOL_NAME
```

根据 `describe` 返回的定义构造一个 JSON 参数对象。例如，如果工具接受 `query` 字符串：

```sh
printf '%s\n' '{"query":"launch checklist"}' | \
  owlspace --profile PROFILE --workspace WORKSPACE_ID connectors call \
    --scope workspace --connector CONNECTOR_SLUG --tool TOOL_NAME
```

将占位符替换为实际值。管道输入属于非交互模式，即便已设置默认配置档，也要显式传入 `--profile` 和 `--workspace`。使用已保存且适用范围为 `all` 的 PAT，或在 `connectors call` 前用 `--agent AGENT_ID` 选择 Agent 凭据。Agent 使用个人连接器时，传入 `--scope personal`，并在调用参数中添加 `--delivery DELIVERY_ID`。`--scope workspace` 选择连接器所在的命名空间，`--workspace WORKSPACE_ID` 选择用于授权请求的工作区。

通过 Remote MCP 调用时，使用 `call_read_tool` 查询 `connectors.list_connectors`、`connectors.list_connector_tools`、`connectors.discover_connector_tools` 和 `connectors.describe_connector_tool`。调用 `connectors.call_tool` 要使用 `call_write_tool`，即使上游工具只读取数据。

## 处理被中断的调用

每次调用，代理只向上游发送一次请求。重试前，请根据返回结果决定下一步：

- `needs_auth`：重新连接，确认上次请求未执行后再重试。
- `connector_busy`：当前并发数已达上限，等其他请求完成后再试。
- `outcome_unknown`：超时后可能无法确定操作结果。重试前，先到上游核对操作是否已生效。
- `response_too_large` 且 `executed: true`：操作已经完成，返回结果超过了大小限制。请到服务商平台查看结果，再次写入可能造成重复操作。

出站 OAuth 和目录请求都遵循当前实例的 URL 和网络出口策略。自托管时可设置 `OWLSPACE_CONNECTOR_ALLOW_PRIVATE_HTTP=false`，要求 Remote MCP 连接器使用带 DNS 主机名的 HTTPS 地址。参见[服务端配置](./configuration.md)。
