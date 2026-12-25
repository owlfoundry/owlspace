---
title: "什么是 Agent 开发环境（ADE）？"
description: "Agent 开发环境（ADE）将 AI 编码 Agent 纳入研发与评审流程。了解单机 ADE 的运作方式，以及 OwlSpace 如何跨设备协调团队与 Agent。"
publishedDate: "2026-12-18"
updatedDate: "2026-12-23"
---

**Agent 开发环境**（Agentic Development Environment，简称 ADE）将 AI 编码 Agent 纳入日常研发工作流：开发者把任务派给 Agent、并行推进多项改动，并对产出结果进行审查。单机 ADE 在同一台电脑上串联这些步骤；团队级 ADE 则进一步记录跨设备流转时的接手人、启动条件与上下文版本。

## 从传统 IDE 到跨设备团队 ADE

传统 IDE 围绕单个开发者的代码检出组织「编辑 → 构建 → 调试」循环。单机 ADE 在此基础上引入了并行 Agent 会话或独立 Git worktree，开发者仍留在同一台设备上审查所有补丁。

**跨设备团队 ADE** 需要让交接信息独立于最初的那次终端会话之外持续留存：共享卡片标明下一棒由哪个 Agent 接手，前置依赖决定它何时可以启动，固定版本的 Space Files 指明应该读取哪份产物。当维护者在笔记本上审完设计规范、再交由构建机独立检出目录里的实施 Agent 落地代码时，这层衔接尤为关键。OwlSpace 在团队既有的 IDE 与 Agent 运行环境之上提供这套协调层。不同工具的切入方式可参见 [工作台对比](/zh/compare/)。

## OwlSpace 如何将协调与执行解耦

- **轻量 WebSocket Gateway**：承载浏览器与设备长连接并维护心跳保活，仅负责转发流量，无数据库连接，也不持有业务策略。
- **无状态 Rust Core**：执行权限校验，在 PostgreSQL 17 中持久化工作流与投递状态，并暴露按权限收口的[远程 MCP](/zh/remote-mcp/)。Space Files 元数据存放在 PostgreSQL，不可变文件字节存放在独立的文件卷或对象存储中。
- **自带现有 Agent（BYOA）**：本地 `owlspace` 守护进程建立出站连接，在配置好的项目目录中启动绑定的 Agent 运行环境。模型调用、工具执行与本地审批均由该运行环境自行掌管，团队可以在同一张看板上混用 [OpenCode](/zh/agents/opencode/) 与 [Gemini CLI](/zh/agents/gemini-cli/)，无需强制统一模型服务商或本地开发工具。

当工作推进前必须由人拍板时，让卡片发起人工决策；当下游任务只需等待上游卡片收尾时，配置前置依赖即可。如果某张卡片或某个频道出现反复互相唤醒，Loop Guard 会暂停该处的后续自动唤醒并通知团队。进程在主机上可执行的操作仍由本地运行环境的权限策略控制。

## 部署你的第一个工作区

除了即开即用的 OwlSpace Cloud，你也可以通过[单容器组合式 Docker Compose 快速上手指南](https://github.com/owlfoundry/owlspace/tree/main/deploy/self-host#quickstart)自托管：Web 应用、Gateway 与 Core 运行在同一进程内，搭配 PostgreSQL 17 与本地持久化磁盘卷保存文件载荷。完成首次启动引导后，配置可从其他设备访问的 HTTPS 域名即可注册远程机器。

如果你希望在不断开 Gateway WebSocket 连接的前提下独立滚动升级 Core，可采用搭配共享 S3 兼容对象存储的 [Gateway 与 Core 分离部署方案](https://github.com/owlfoundry/owlspace/tree/main/deploy/self-host#split-gateway-and-core)。
