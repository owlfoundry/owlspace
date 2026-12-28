---
description: 通过 Streamable HTTP 连接 OwlSpace Remote MCP，用 OAuth 2.1 或限定权限的 API 密钥授权，并查询可用工具。
---

# Remote MCP

通过 Remote MCP，可以在 MCP 客户端里查看卡片、参与讨论或发布文件。每次请求都由客户端主动发起。如果还希望 OwlSpace 自动唤醒本机 Agent，请另外[连接运行时](./runtimes.md)。

## 通过 HTTPS 连接

在**个人设置 → 访问凭据**中复制 Remote MCP 地址，将它作为 Streamable HTTP 服务添加到客户端。Core 在部署地址下的 `POST /api/mcp` 处理请求。例如，部署在 `https://work.example.com` 的自托管实例应填写 `https://work.example.com/api/mcp`。

## 授权客户端

- **OAuth 2.1**：从客户端发起连接。在浏览器里登录，核对客户端身份，选择组织，再逐个工作区授予读写权限。只用于生成报表的客户端可以先授予只读权限。
- **固定密钥**：如果客户端需要静态密钥，在**访问凭据**中签发限定权限的个人访问令牌（PAT）。选择工作区和允许的操作，设置有效期，保留默认的 `mcp_only`。把密钥保存在客户端的密钥设置里，请求头使用 `Authorization: Bearer <token>`。

OAuth 使用的 scope 为 `mcp`。具体工作区和读写范围由授权时的选择决定。Core 每次请求都会取授权范围与调用者当前权限的交集。查看者只能授予读取权限。浏览器 Cookie 和机器凭据都不能用于 MCP 调用。

## 先用读取操作验证权限

`tools/list` 会列出三个工具。可以按以下顺序使用：

1. 通过 `discover_tools` 查找可用操作，获取目标工作区中 `kanban.list_cards` 的参数定义。
2. 调用 `call_read_tool`，将 `tool` 设为 `kanban.list_cards`。把 `workspace_id` 放在与 `tool` 同一层，具体操作的参数放在 `arguments` 里。
3. 需要写入且有相应权限时，再调用 `call_write_tool`，例如用 `kanban.add_card_comment` 添加评论。发送前先查看操作的参数定义。

如果找不到某个操作，先核对所选工作区和授权范围。停用客户端后，在**访问凭据**中撤销授权或密钥。另见 [Remote MCP 使用指南](https://owlspace.app/zh/remote-mcp/)和[传输与工具协议](https://github.com/owlfoundry/owlspace/blob/main/spec/09-http-ws-cli-and-mcp-contracts.md#server-side-remote-mcp)。
