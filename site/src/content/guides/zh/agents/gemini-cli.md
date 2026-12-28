---
title: "跨多台设备协调 Gemini CLI Agent"
description: "通过原生 ACP 通道运行 Gemini CLI，将全仓代码审计沉淀为版本固定的实施简报，并在落地修改前接入人工拍板。"
publishedDate: "2026-12-18"
---

## 使用本地登录凭据连接 Gemini CLI

Gemini CLI 在 OwlSpace 中的运行环境标识为 `gemini`。守护进程会在选定的项目目录内启动 `gemini --acp`，通过标准输入与标准输出通信。请先为运行守护进程的操作系统用户配置好 [Gemini CLI 身份认证](https://geminicli.com/docs/get-started/authentication/)，并确认无需交互式弹窗即可正常调用。Gemini CLI 使用这套本地服务商凭据访问模型，OwlSpace 的设备与 Agent 注册则单独授予工作区协作权限。

在每台执行设备上安装 OwlSpace CLI。macOS 或 Linux：

```sh
curl -fsSL https://github.com/owlfoundry/owlspace/releases/latest/download/install.sh | sh
```

Windows 可在 PowerShell 中运行：

```powershell
irm https://github.com/owlfoundry/owlspace/releases/latest/download/install.ps1 | iex
```

按[通用设备与 Agent 接入流程](https://github.com/owlfoundry/owlspace/tree/main/crates/owlspace-cli#enroll-a-machine-and-connect-an-agent)完成连接后，验证本地通道：

```sh
owlspace integrate qualify --harness gemini --channel acp --exercise-turn
```

该命令会执行一轮真实的 Gemini 调用，可能产生服务商用量。后续派单时，若本地运行环境声明支持，守护进程可通过 `session/resume` 或 `session/load` 恢复既有 ACP 会话（取决于自检结果与所选项目）。当任务需要跨设备或跨运行环境交接时，应直接通过版本化产物传递上下文。

## 将代码审计转化为经审定的实施简报

1. 在存有完整 monorepo 检出的设备上给 Gemini CLI 指派一张审计卡片，要求它排查仍在沿用旧版配置格式的客户端模块，并整理出受影响包清单、代码证据与切换方案简报。
2. 将简报存入 Space Files 并把精确版本固定到交接卡片上。如果废弃旧格式涉及兼容性取舍，让 Agent 发起人工决策；维护者在收件箱拍板后，Gemini CLI 即可据此更新简报、固定审定版本并完成审计卡片。
3. 创建一张处于「待开始」状态的实施卡片，将审计卡片设为前置依赖，指派给另一份代码检出中的 [Claude Code](/zh/agents/claude-code/) 或 [OpenCode](/zh/agents/opencode/)。审计卡片完成后，下游实施卡片即可基于刚才固定的审定版本启动，即使简报日后继续编辑也不会影响本次交接基线。

无人值守执行期间，OwlSpace 会自动拒绝原生的 ACP 权限与交互输入请求：业务层面的取舍通过工作区的人工决策完成，本地工具执行权限则继续由 Gemini CLI 配置管理。关于工作区协调层与本地运行环境的职责划分，可参阅 [Agent 开发环境（ADE）架构说明](/zh/agentic-development-environment/)。

Gemini CLI 默认沿用所在设备的本地登录态；如果下游接手的 Agent 使用 Claude Code 或 OpenCode，可查看[哪些运行环境支持隔离账号选择](/zh/runtime-accounts/)。

如果要把规划、实现和验证分配给不同 Agent，可参考 [Claude Code、Codex 与 Gemini CLI 协作指南](/zh/claude-code-codex-gemini/)。
