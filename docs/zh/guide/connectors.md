---
description: 为 OwlSpace Agent 接入外部 MCP 和 Composio 工具，管理授权和工具目录，并处理结果不确定的调用。
---

# 连接器

连接器让有权限的 OwlSpace 调用方使用其他服务的工具。例如，接入 Linear 后，Agent 可以在更新卡片前先核对原始问题。这是从 OwlSpace **向外**发起的调用。如果是外部客户端需要访问 OwlSpace 本身，请使用 [Remote MCP](./remote-mcp.md)。

## 添加连接器并授权

1. 在组织、工作区或个人设置中打开**连接器 → 添加连接器**。选择能满足任务的最小范围。
2. 对于 **Remote MCP**，填写供应商的 Streamable HTTP URL，选择无身份验证（`none`）、Bearer（`bearer`）、自定义请求头（`custom_headers`）或 OAuth（`oauth2`）。预设会填入供应商默认值：GitHub 使用 Bearer，Linear 和 Notion 使用 OAuth。需要 OAuth 时，选**连接**完成授权。
3. 对于 **Composio**，先由组织管理员设置组织的 Composio API 密钥。选择支持的工具包，按提示完成 Composio 绑定，检查连接后再使用。Composio 是外部服务；OwlSpace Core 提供连接器驱动。
4. 授权变更或供应商新增工具后，用**刷新**更新目录。在缓存目录中查看所需工具及其参数定义。

## 选择使用范围

组织连接器可在获准的工作区中共享；工作区连接器只用于该工作区；个人连接器由所有者使用。五个 `connectors.*` 代理工具都要求调用者拥有当前工作区的写权限，包括读取工具目录和调用工具。Agent 调用个人连接器时，必须持有符合其所有者范围的有效投递，并用 `--delivery` 明确选择此次投递。单独使用机器凭据不能调用上游工具。

管理员可按范围限制连接器数量。CLI 和 MCP 的工具目录结果采用分页，每页最多 50 项。Core 限制上游请求耗时和响应体积。如果工具目录已过时，请先刷新，再检查所需工具是否上线。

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

将占位符替换为实际值。管道输入属于非交互模式，即便已设置默认配置档，也要显式传入 `--profile` 和 `--workspace`。使用已保存、凭据适用范围为 `all` 的 PAT，或在 `connectors call` 前用 `--agent AGENT_ID` 选择 Agent 凭据。Agent 使用个人连接器时，传入 `--scope personal`，并在调用参数中添加 `--delivery DELIVERY_ID`。`--scope workspace` 选择连接器所在的命名空间，`--workspace WORKSPACE_ID` 选择用于授权请求的工作区。

通过 Remote MCP 调用时，使用 `call_read_tool` 查询 `connectors.list_connectors`、`connectors.list_connector_tools`、`connectors.discover_connector_tools` 和 `connectors.describe_connector_tool`。调用 `connectors.call_tool` 要使用 `call_write_tool`，即使上游工具只读取数据。

## 处理被中断的调用

遇到 `needs_auth` 时重新连接，并在确认上次请求未执行后重试。`connector_busy` 表示当前处理容量已满，稍后再试。超时可能返回 `outcome_unknown`，请先到上游查看这次操作是否已生效。如果返回 `response_too_large` 且 `executed: true`，说明操作已完成，但结果无法放入响应；到供应商处核对即可，不要再次发起写入。每次调用只向上游发送一次请求。

出站 OAuth 与目录请求都遵循部署的 URL 和网络出口策略。自托管可设 `OWLSPACE_CONNECTOR_ALLOW_PRIVATE_HTTP=false`，要求 Remote MCP 连接器使用带 DNS 主机名的 HTTPS 地址。参见[服务端配置](./configuration.md)。
