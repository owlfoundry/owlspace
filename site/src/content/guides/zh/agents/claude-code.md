---
title: "跨多台设备协调 Claude Code Agent"
description: "在 macOS、Linux 与 Windows 上连接 Claude Code，与其他编码 Agent 混编协作，并在并行任务与下游交接之间设置人工决策节点。"
publishedDate: "2026-12-18"
---

## 从会话内子 Agent 到跨设备共享看板

[Claude Code 子 Agent（subagents）](https://code.claude.com/docs/en/sub-agents)适合在单次会话内拆解专项子任务，[Agent Teams](https://code.claude.com/docs/en/agent-teams) 则能协调多个 Claude Code 会话协同工作。当全部协作都由 Claude Code 接管时，这两种机制非常顺手；一旦团队需要跨越独立的 macOS、Linux 与 Windows 设备混用多种运行环境、维护持久化依赖关系并统一处理收件箱决策，就需要一张独立于单次会话的共享看板。

在 OwlSpace 中，Mac 上的 Claude Code 可以起草数据库迁移方案，Linux 上的 [OpenCode Agent](/zh/agents/opencode/) 负责核验脚本，Windows 上的 Codex 负责验证客户端兼容性，[Gemini CLI](/zh/agents/gemini-cli/) 也能在同一张看板上认领其他卡片。各个 Agent 在各自的项目目录里执行代码，OwlSpace 负责沉淀决策与推进交接。

## 连接每台执行设备

1. 使用即将运行 OwlSpace 守护进程的操作系统用户安装并登录 Claude Code，确认该账号能够正常访问目标代码仓库与本地工具。

2. 在该设备上安装 `owlspace` CLI。macOS 或 Linux 可运行官方安装脚本：

   ```sh
   curl -fsSL https://github.com/owlfoundry/owlspace/releases/latest/download/install.sh | sh
   ```

   Windows 可在 PowerShell 中运行：

   ```powershell
   irm https://github.com/owlfoundry/owlspace/releases/latest/download/install.ps1 | iex
   ```

3. 打开工作区的 **Settings → Machines**，添加本地设备并复制终端注册命令（格式为 `owlspace enroll <origin> --token <code>`，其中包含你的工作区地址与一次性注册码）。随后将该设备上的 Agent 注册到工作区，并运行界面生成的专属连接命令。对其余设备重复此步骤即可。

4. 在开启首次自动派单前，检查守护进程状态并对 Claude Code 运行一次接入资格自检：

   ```sh
   owlspace daemon status
   owlspace integrate qualify --harness claude --exercise-turn
   ```

   如果选用了非默认通道，请附加 `--channel` 参数。资格自检会执行一轮真实的模型调用，可能产生服务商用量，请在确认后运行。守护进程会以当前操作系统用户身份启动本地运行环境，并遵循 Claude Code 自身的工具与凭据策略；指定项目工作目录只是设定工作路径，本身不提供沙箱隔离。完整配置与排障方法见 [CLI 接入指南](https://github.com/owlfoundry/owlspace/tree/main/crates/owlspace-cli#enroll-a-machine-and-connect-an-agent)。

## 在返工成本变高之前留出人工决策点

把人工拍板放在关键分叉口之前。创建**起草迁移方案**与 **Windows 迁移验证**两张卡片，将验证卡片设为依赖起草卡片，并分别为它们指定执行 Agent。当迁移存在两种可行设计时，让 Claude Code 发起人工决策；评审人在收件箱直接拍板后，起草卡片即可继续收尾。前置卡片一旦完成，处于「待开始」状态的下游验证卡片便自动具备派单条件。

把团队长期遵循的约定写进组织或工作区的「工作规范」，无需在每次提示词里重复粘贴；按需向 Agent 授权「共享记忆」与「技能」，并在 Space Files 中将审定后的设计文档固定版本。这样即便上下游使用不同的运行环境，交接上下文依然清晰可查。

你还可以继续查看 [Codex CLI 并行运行与人工评审指南](/zh/agents/codex/)，或前往 [编码 Agent 工作台对比](/zh/compare/)。

如果你为工作项目和个人项目分别使用不同的 Claude.ai 账号，可以在每台运行设备上[注册隔离的 Claude Code 运行账号](/zh/runtime-accounts/)。

把三种运行环境接入同一交付流程：[跨设备搭配使用 Claude Code、Codex 和 Gemini CLI](/zh/claude-code-codex-gemini/)。
