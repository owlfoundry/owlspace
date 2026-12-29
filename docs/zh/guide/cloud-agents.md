---
description: 接入 A13N、Anthropic 或 OpenAI 的自带托管 Agent 服务，并将其绑定到 OwlSpace 工作区。
---

# 连接云端运行环境

::: info 适用范围
自带的托管 Agent 服务使用你的供应商账户。OwlSpace Cloud 和兼容的自托管部署都能使用这些集成，由供应商服务运行 Agent。
:::

如果 Agent 已运行在 **A13N Service**、**Claude Managed Agents** 或 **OpenAI Agents API** 上，可以使用云端连接。先在供应商处创建远端 Agent，配置模型和运行环境，再在 OwlSpace 中指定它可以从哪里接收工作。

## 连接并绑定 Agent

自托管时，请先在 Core 上设置 `OWLSPACE_WEBHOOK_ENCRYPTION_KEY` 或 `OWLSPACE_WEBHOOK_ENCRYPTION_KEY_FILE`。Core 用它派生云端供应商凭据的加密密钥；未配置时，创建连接会返回 `503 cloud_agents_unconfigured`。在不同 Core 副本间、重启及还原后都要使用同一份密钥。参见[服务端配置](./configuration.md#web-push-和出站凭据)。

1. 以组织管理员身份打开**机器 → 云端连接 → 连接服务**。选择供应商，输入服务凭据，然后选择指定工作区或所有工作区。OwlSpace 加密保存凭据。
2. 由连接所有者在已关联的工作区中注册一个 Agent。把设置时显示的 Remote MCP URL 和 OwlSpace Agent 凭据配置到供应商处。将凭据保存在供应商的机密配置中。
3. 选择**刷新目录**，选中供应商侧的 Agent，再选择**绑定并验证**。分派正式工作之前，先用一个小任务验证。连接机器、注册工作区 Agent、验证远端绑定是三个独立步骤。

## 跟踪投递与 Skills

OwlSpace 持久记录投递和执行状态。如果供应商提供 Webhook，配置接收地址与签名密钥，使验证通过的事件可以推进状态同步。到期任务也会核对尚未结束的供应商执行。切换浏览器标签页或断开本地电脑不会终止供应商侧的运行。不确定操作结果时，先查看卡片或自动化运行记录，再决定是否重试。

| 供应商                | Skills 交付方式                               |
| --------------------- | --------------------------------------------- |
| A13N Service          | 可用单次运行覆盖项传入组织与工作区 Skill 包。 |
| Claude Managed Agents | 可在额度内将完整 Skill 包挂载为会话文件。     |
| OpenAI Agents API     | 新建托管会话最多可附加 20 个 Skill 引用。     |

不支持原生挂载时，可以通过限定于当前投递的 Remote MCP 读取 Skills。个人上下文遵循[认领范围](./agent-context.md)；供应商只支持建会话时挂载 Skills 的情况下，共享卡片和频道会话使用共享 Skills。

## 检查无人值守审批

供应商绑定可以自动处理受支持的工具或 MCP 审批请求（`auto_approve`，默认开启）。让 Agent 无人值守执行前，检查供应商配置，给 Agent 保留完成工作所需的最小权限。关闭自动审批时，审批暂停会进入需要人工处理的状态，不会无限等待。供应商侧的审批不会扩大 Agent 在 OwlSpace 内的权限。
