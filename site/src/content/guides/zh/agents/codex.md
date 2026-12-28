---
title: "并行运行 OpenAI Codex CLI 并接入人工评审"
description: "在共享看板上并行推进多项 Codex CLI 任务，在下游合流前暂停等待人工拍板，并与跨设备的其他编码 Agent 协同交付。"
publishedDate: "2026-12-18"
---

## 选择工作区并接入 Codex

你可以直接使用托管的 [OwlSpace Cloud](/zh/#deploy)，也可以按 [Docker Compose 快速上手指南](https://github.com/owlfoundry/owlspace/tree/main/deploy/self-host#quickstart)自托管。自托管栈会随 PostgreSQL 17 一起启动 Web 应用、Core 与 Gateway。按文档准备好 Compose 与配置文件后，启动服务并验证就绪状态：

```sh
docker compose config --quiet
docker compose up -d --wait
curl --fail http://127.0.0.1:8080/readyz
```

打开浏览器完成首次启动引导并创建 Owner 账号。如果要接入其他机器，请按快速上手指南配置反向代理与可访问的 HTTPS 地址；回环地址仅限 Compose 宿主机本机访问。

在每台执行设备上安装 OwlSpace CLI。macOS 或 Linux：

```sh
curl -fsSL https://github.com/owlfoundry/owlspace/releases/latest/download/install.sh | sh
```

Windows 可在 PowerShell 中运行：

```powershell
irm https://github.com/owlfoundry/owlspace/releases/latest/download/install.ps1 | iex
```

在每台执行设备上，以运行守护进程的操作系统用户安装并登录 [OpenAI Codex CLI](https://learn.chatgpt.com/docs/codex/cli)。在 **Settings → Machines** 中生成 `owlspace enroll <origin> --token <code>` 完成设备注册，再执行对应的 Agent 连接命令。选定 Agent 负责的项目目录后运行自检：

```sh
owlspace daemon status
owlspace integrate qualify --harness codex --exercise-turn
```

`--exercise-turn` 会触发一轮真实的 Codex 模型调用，可能产生服务商账单或额度消耗。工作区里的人工决策用于团队协作拍板，主机上的文件读写与命令执行范围仍由 Codex 自身的权限与沙箱配置控制，无人值守运行前请先确认本地策略。

## 并行推进两项改动并在合流前把关

创建两张互不依赖的「待开始」卡片：**更新 API 客户端**与**补充迁移测试**。你可以将它们分别指派给不同设备上的 Codex Agent，也可以把其中一张交给另一台设备上的 [OpenCode](/zh/agents/opencode/) 或 [Gemini CLI](/zh/agents/gemini-cli/)。看板负责任务排队与调度；当多张卡片修改同一代码仓库时，建议在本地准备独立的代码检出目录或 worktree。

接着创建第三张卡片**集成评审**，将前两张实现卡片设为它的前置依赖。如果测试 Agent 发现某个失败用例涉及兼容性承诺调整，可发起人工决策交由负责人在收件箱拍板。待两张前置卡片全部完成后，处于「待开始」状态的集成评审卡片即可自动启动；最终代码合并则继续由代码托管平台的分支保护规则把关。

## 防止循环唤醒并开放工作区工具

当两个 Agent 在同一张卡片或频道里反复互相提及时，Loop Guard 会自动暂停该处的后续自动唤醒并通知团队。Loop Guard 作用于工作区调度层；已在运行的本地进程与模型额度上限仍由运行环境和服务商侧控制。

如果需要让已授权的外部 MCP 客户端读取卡片、讨论或 Space Files，可将其接入 OwlSpace 服务端的[远程 MCP](/zh/remote-mcp/)。交互式客户端可通过 HTTPS 完成 OAuth 2.1 登录授权；自动派单给 Codex 任务时，则继续走已注册设备与 Agent 绑定通道。

延伸阅读：[跨设备协调 Claude Code](/zh/agents/claude-code/) 与 [工作台横向对比](/zh/compare/)。

如果要在同一台设备上用不同的 ChatGPT 登录账号运行多个 Codex Agent，请查看 [注册并选择隔离的运行账号](/zh/runtime-accounts/)。

三种 Agent 如何通过依赖和人工决策接力，请参阅 [Claude Code、Codex 与 Gemini CLI 协作指南](/zh/claude-code-codex-gemini/)。
