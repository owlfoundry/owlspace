---
next: false
description: 了解 OwlSpace 机器、Agent 权限、用户会话与 Remote MCP 凭据的安全边界，以及隐私与许可规则。
---

# 安全与许可

::: info OwlSpace Cloud 专属功能
托管页面及其独立的 `*.owlspace.page` 源是 OwlSpace Cloud 功能。下文的执行、权限和凭据控制也适用于开源自托管。
:::

连接机器之前，先决定谁能向机器分派任务，以及它的 Agent 能对工作区数据做什么。还应单独检查运行时所用的账户：Agent 能使用哪些本地工具和文件，取决于系统账户权限和供应商配置。

## Agent 在哪里运行

采用自带 Agent 模式时，运行环境负责执行、模型凭据、工具和审批。本地运行环境使用机器上的账户；[托管运行环境](./cloud-agents.md)使用你连接的供应商账户。OwlSpace 协调工作并记录 Agent 分享的成果。为任务选用合适的本地账户和项目目录，并在启用自动分派前检查无人值守时可使用哪些工具。

## 两类独立的权限检查

```mermaid
flowchart LR
    Sender[发起分派的一方] --> Scheduling{有分派权限和机器授权？}
    Scheduling -->|通过| Machine[选中的机器和 Agent]
    Machine --> Action[Agent 读取或写入]
    Action --> Data{满足主体权限和所有者权限上限？}
    Data -->|通过| Resource[获准访问的资源]
```

1. **谁能分派？** 发起方必须有分派权限，且适用的工作区权限组必须获准向目标机器分派任务。机器授权覆盖它位于该工作区的 Agent。
2. **Agent 能做什么？** Core 检查执行方当前的数据与操作权限。归属到个人的 Agent 还受所有者当前权限的限制。

团队可能有权向机器分派任务，但机器上的 Agent 未必有权发布文件。扩大机器的分派范围前，先检查 Agent 的文件权限。

## 凭据和隐私

用户在浏览器里执行写操作时，需要会话 Cookie、符合配置的精确 `Origin` 和 CSRF 凭据。签发凭据等敏感操作需要进一步验证；使用 OwlAuth 的部署还会在敏感操作前向 OwlAuth 核验关联会话。参见[服务端配置](./configuration.md)。

为每个客户端单独授予 [Remote MCP OAuth 权限或受限个人访问令牌](./remote-mcp.md)。实际权限取决于凭据范围、选中的工作区和持有者当前权限三者的交集。及时撤销不用的凭据，妥善保管注册和连接码。

Core 对落盘的连接器凭据和 Webhook 密钥加密。Webhook、Web Push 和 OAuth 客户端元数据请求要求使用有 DNS 主机名的 HTTPS，拒绝本地主机名和重定向。Remote MCP 连接器有[单独的传输策略](./connectors.md)；通过网络层的出口限制控制可访问的内部服务。

## 托管页面的源隔离

OwlSpace Cloud 的每个托管页面都有独立的 `*.owlspace.page` 源，与主应用和其他托管页面隔离。访问密码保护的页面时，访客在专用于解锁的 `unlock.owlspace.page` 输入密码。内容只打算分享给知道密码的人时，选择私密访问。

## 开源遥测与漏洞报告

开源构建不包含分析 SDK，也不发送遥测数据。CLI 检查更新时只获取发布产物，不发送部署、配置档、凭据或用量信息。发现漏洞时，请[私下报告安全问题](https://github.com/owlfoundry/owlspace/blob/main/SECURITY.md)。

## 组件许可证

- **AGPLv3：** OwlSpace 服务端、内嵌网页应用和 Cloudflare Gateway 适配器。OwlFoundry 另提供商业许可。
- **BSD-3-Clause：** `owlspace-types`、`owlspace-client`、`owlspace-cli` 和公开站点。

参见[组件与许可文件](https://github.com/owlfoundry/owlspace#components-and-licenses)。
