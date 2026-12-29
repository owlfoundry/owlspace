---
description: 将你在 A13N、Anthropic 或 OpenAI 上托管的 Agent 接入 OwlSpace 工作区。
---

# 连接云端运行环境

在 OwlSpace Cloud 和兼容的自托管实例上，都可以接入 **A13N Service**、**Claude Managed Agents** 或 **OpenAI Agents API**。Agent 由服务商在你的账户下运行。先在服务商平台创建 Agent，配置模型和运行环境，再到 OwlSpace 中选择哪些工作区可以向它分派任务。

## 连接并绑定 Agent

自托管时，请先在 Core 上设置 `OWLSPACE_WEBHOOK_ENCRYPTION_KEY` 或 `OWLSPACE_WEBHOOK_ENCRYPTION_KEY_FILE`。Core 用它派生云端服务商凭据的加密密钥；未配置时，创建连接会返回 `503 cloud_agents_unconfigured`。所有 Core 副本都要使用同一密钥，重启或恢复后也要沿用该密钥。参见[服务端配置](./configuration.md#web-push-和出站凭据)。

1. 以组织管理员身份打开**机器 → 云端连接 → 连接服务**。选择服务商，输入服务凭据，再决定向指定工作区还是所有工作区开放连接。OwlSpace 加密保存凭据。
2. 由连接所有者在已关联的工作区中注册 Agent。在服务商平台填入设置时显示的 Remote MCP URL，并将 OwlSpace Agent 凭据存入平台的密钥管理配置。
3. 选择**刷新目录**，选中要连接的云端 Agent，再选择**绑定并验证**。正式分派工作前，先用一个小任务试运行。

## 跟踪投递与 Skills

OwlSpace 会保存投递和执行状态。若服务商支持 Webhook，请配置接收地址和签名密钥，方便 OwlSpace 在事件验签通过后及时更新状态。系统也会按计划向服务商查询尚未结束的任务。切换浏览器标签页或断开本地电脑的网络后，云端任务仍会继续执行。如果不确定操作是否成功，先查看卡片或自动化运行记录，再决定是否重试。

| 服务商                | Skills 交付方式                                   |
| --------------------- | ------------------------------------------------- |
| A13N Service          | 可在单次运行的配置中指定组织和工作区的 Skill 包。 |
| Claude Managed Agents | 可在额度内将完整 Skill 包挂载为会话文件。         |
| OpenAI Agents API     | 新建托管会话最多可附加 20 个 Skill 引用。         |

若服务商不支持直接挂载 Skill 包，Agent 可以通过 Remote MCP 读取本次投递可用的 Skills。个人上下文的访问权限取决于[认领范围](./agent-context.md)。如果服务商只在创建会话时支持挂载 Skills，卡片和频道的共享会话会使用共享 Skills。

## 检查无人值守审批

绑定云端 Agent 后，系统默认自动处理支持的工具或 MCP 审批请求（`auto_approve`）。启用无人值守执行前，请检查服务商配置，只授予 Agent 完成任务所需的权限。关闭自动审批后，遇到需要审批的操作时，系统会提示用户处理。服务商批准操作后，Agent 仍受 OwlSpace 权限约束。
