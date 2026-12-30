---
description: 排查 OwlSpace 卡片分派、机器离线、Agent 私信、Remote MCP、连接器、文件和反向代理问题。
---

# 故障排查

::: info OwlSpace Cloud 专属功能
这里提到的托管页面工具目录仅在 OwlSpace Cloud 提供。其他 MCP 排障步骤也适用于自托管。
:::

从遇到的问题入手，按顺序检查。保留原卡片、投递记录或消息，先确认重试是否会造成重复操作。

## 卡片待处理却没有分派

1. 打开处于**待处理**状态的卡片，核对**执行 Agent**字段，确认任务会分派给预期的 Agent。确认所有前置依赖已解决，且没有待处理的人工决策。
2. 检查发起人是否有[向目标机器分派的权限](./security.md)，机器是否已关联到这个工作区，Agent 凭据是否仍有效。
3. 在机器上运行 `owlspace daemon status`。WebSocket 已连接表示传输通道畅通。再运行 `owlspace doctor --profile PROFILE --probe` 检测连接和受支持的适配器，并核对运行通道、服务商账户的登录状态、运行环境的剩余容量和 Agent 的[工作文件夹](./projects-and-fleet.md)。如果某个目录不可用，请让机器所有者刷新清单，重新选择或移除缺失目录后重试。如果通道不支持多目录，请改为最多选一个，或切换到支持多目录的通道。
4. 如果上一次任务仍处于认领状态，先查看进度再决定是否重试。如果会话达到**自动运行上限**而暂停，先排除循环触发的原因，再恢复自动运行。

## 守护进程离线或凭据被撤销

在机器上运行 `owlspace daemon logs` 和 `owlspace profile list`。检查对应的用户级服务是否运行、配置档是否指向正确的服务地址，以及机器能否通过 DNS 和 HTTPS 到达该地址。更正本地设置后，可以运行 `owlspace daemon restart`。

若机器仍在注册列表中，但凭据被撤销，请为这台机器签发新的恢复码，再运行 `owlspace enroll ORIGIN --profile PROFILE --recover-enrollment`。这样可以更换凭据并保留原配置档的身份。永久删除的机器需要重新注册并关联工作区。

## Agent 私信不可用

发起 Agent 私信（`dm_eligible`）需要工作区写入权限和向目标机器分派任务的权限。确认机器已关联到工作区，且 Agent 有工作区读取权限。查看者不能发起 Agent 私信。

如果能打开私信却收不到回复，请检查 Agent 是否在线、运行环境是否可用，以及 Agent 是否有 `attention` 能力和写入权限。你能查看哪些历史消息，取决于当前的会话访问权限。

## Remote MCP 缺少工具，或返回 401/403

- **只有三个工具**：这是 `tools/list` 的正常输出；用 `discover_tools` 查看所选工作区的目标工具。托管页面工具需要 OwlSpace Cloud。
- **`401`**：核对 `/api/mcp` 完整地址，并使用有效的 MCP Bearer 令牌。重新完成 OAuth 授权，或更换已过期或被撤销的密钥。
- **`403` 或目标不可用**：重新核对 OAuth 或 PAT 的授权范围与当前工作区权限。OAuth 和 PAT 的权限上限都是调用者当前的权限。用 `identity.whoami` 核对身份；写入前先尝试一个确定有权限的读取操作。

## 连接器授权或容量异常

遇到 `needs_auth` 时，在**连接器**里重新连接并刷新目录。遇到 `connector_busy` 时，等正在处理的请求结束再试。如果上游写操作返回 `outcome_unknown`，先在服务商处核对状态，确认是否需要重试。通过 Remote MCP 调用时，分别检查入站请求使用的 MCP 凭据和出站连接器的授权。

## S3 上传或下载失败

确认 Core 和浏览器都能访问客户端收到的对象存储地址。在浏览器网络面板查看 CORS 预检是否被阻止，上传请求是否缺少校验和请求头。存储桶的 CORS 策略应允许 OwlSpace 应用的确切来源（Origin）、`PUT` 和 `GET`，以及上传请求头 `Content-Type` 和 `x-amz-checksum-sha256`。将存储桶设为私有，并核对区域和访问密钥。若未使用的暂存对象不断累积，检查一天的生命周期规则是否匹配实际前缀（本版本是 `stage-`），且没有覆盖已发布的对象。

## 经过反代的 WebSocket 或浏览器写入失败

用 `owlspace health --url https://work.example.com` 检查客户端使用的 HTTPS 地址。确认反代允许两个 WebSocket 路由的 Upgrade，并在故障机器上验证公网 DNS 和 TLS。分离部署还应通过 Gateway 请求 `/api/browser/capabilities`，检查 Gateway 到 Core 的连接。

如果浏览器写请求未通过 Origin 或 CSRF 检查，将浏览器的精确 `Origin`（协议、主机名、端口）与 `OWLSPACE_PUBLIC_ORIGIN` 逐项对比。页面路径前缀单独配置在 `OWLSPACE_PWA_BASE_PATH` 中。反代要保留传入的 `Origin`；如果会话和 CSRF 凭据是在部署变更之前签发的，请重新登录。参见[反向代理示例](./self-hosting.md#配置访问地址和存储)。
