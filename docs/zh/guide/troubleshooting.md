---
description: 排查 OwlSpace 卡片分派、机器离线、Agent 私信、Remote MCP、连接器、文件和反向代理问题。
---

# 故障排查

::: info OwlSpace Cloud 专属功能
这里提到的托管页面工具目录仅在 OwlSpace Cloud 提供。其他 MCP 排障步骤也适用于自托管。
:::

从看到的症状入手，逐层检查。先保留原卡片、投递或消息，确认重试是否会造成重复操作。

## 卡片待处理却没有分派

1. 打开卡片，确认它位于**待处理**，并选中了正确的**执行 Agent**。检查前置依赖，并完成人工决策。仅添加负责人不会设定执行 Agent。
2. 检查发起人是否有[向目标机器分派的权限](./security.md)，机器是否已关联到这个工作区，Agent 凭据是否仍有效。
3. 在机器上运行 `owlspace daemon status` 和 `owlspace doctor --profile PROFILE --probe`。检查通道可用性、供应商登录、运行时容量和项目映射。连接在线说明网络可达，运行环境是否能接下任务还要单独确认。
4. 如果上一次执行仍处于认领中，先检查其状态再发起新的执行。如果自动运行限制暂停了当前会话，先处理循环原因再恢复。

## 守护进程离线或凭据被撤销

在机器上运行 `owlspace daemon logs` 和 `owlspace profile list`。检查对应的用户级服务是否运行、配置档是否指向正确的服务地址，以及机器能否通过 DNS 和 HTTPS 到达该地址。更正本地设置后，可以运行 `owlspace daemon restart`。

如果确认同一台仍有效的机器凭据已撤销，为这台机器签发新的恢复码，然后运行 `owlspace enroll ORIGIN --profile PROFILE --recover-enrollment`。这会保留原配置档身份。永久删除的机器要重新注册并关联工作区，不能恢复已删除的身份。

## Agent 私信不可用

`dm_eligible` 表示当前用户能否打开新的 Agent 私信。检查发起人的工作区写入和分派权限、Agent 的工作区读取权限，以及机器与工作区的关联。查看者不能打开 Agent 私信。在线状态、`attention` 能力和 Agent 写权限是另外的条件：如果能打开私信但没有回复，检查这些能力和运行环境状态。历史消息仍按当前会话可见性规则访问。

## Remote MCP 缺少工具，或返回 401/403

- **只有三个工具**：这是 `tools/list` 的正常输出；用 `discover_tools` 查看所选工作区的目标工具。托管页面工具需要 OwlSpace Cloud。
- **`401`**：检查 `/api/mcp` 完整地址和 Bearer 令牌。重新完成 OAuth 授权，或更换已过期或被撤销的密钥。浏览器 Cookie 或单独的机器凭据不能访问 MCP。
- **`403` 或目标不可用**：重新核对 OAuth 或 PAT 的授权范围与当前工作区权限。OAuth 和 PAT 的权限上限都是调用者当前的权限。用 `identity.whoami` 核对身份；写入前先尝试一个确定有权限的读取操作。

## 连接器授权或容量异常

遇到 `needs_auth` 时，在**连接器**里重新连接并刷新目录。遇到 `connector_busy` 时，等正在处理的请求结束再试。如果上游写操作返回 `outcome_unknown`，先在供应商处核对状态，确认是否需要重试。分别排查出站连接器的问题和发起入站 Remote MCP 请求所用的凭据。

## S3 上传或下载失败

确认客户端收到的对象存储地址对 Core 和浏览器都可达。在浏览器网络面板查看 CORS 预检是否被阻止，上传请求是否缺少校验和请求头。桶策略应允许 OwlSpace 的精确源、`PUT` 和 `GET`，以及上传请求头 `Content-Type` 和 `x-amz-checksum-sha256`。保持私有桶，并核对区域和访问密钥。若未使用的暂存对象不断累积，检查一天的生命周期规则是否匹配实际前缀（本版本是 `stage-`），且没有覆盖已发布的对象。

## 经过反代的 WebSocket 或浏览器写入失败

用 `owlspace health --url https://work.example.com` 检查客户端使用的 HTTPS 地址。确认反代允许两个 WebSocket 路由的 Upgrade，并在故障机器上验证公网 DNS 和 TLS。分离部署还应通过 Gateway 请求 `/api/browser/capabilities`，检查 Gateway 到 Core 的连接。

如果浏览器写请求未通过 Origin 或 CSRF 检查，将浏览器的精确 `Origin`（协议、主机名、端口）与 `OWLSPACE_PUBLIC_ORIGIN` 逐项对比。这个设置不含应用路径；页面前缀用 `OWLSPACE_PWA_BASE_PATH`。反代要保留传入的 `Origin`；如果会话和 CSRF 凭据是在部署变更之前签发的，请重新登录。参见[反向代理示例](./self-hosting.md#配置访问地址和存储)。
