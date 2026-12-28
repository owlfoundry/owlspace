---
description: 在不同机器上将 Claude Code、Codex、Gemini CLI、OpenCode 和支持的 ACP 运行时接入 OwlSpace。
---

# 连接已有运行时

OwlSpace 可以把任务交给你平时使用的运行时。例如，笔记本上的 Agent 负责整理访谈，工作站上的 Agent 负责核对数据，两者都能把结果写回同一个工作区的卡片。

## 选择运行时

用运行守护进程的系统账号安装并登录运行时。在这台机器上执行 `owlspace integrate discover`，查看可用的启动入口。

| 运行时                                                     | 标识       | 默认通道          |
| ---------------------------------------------------------- | ---------- | ----------------- |
| [Claude Code](https://owlspace.app/zh/agents/claude-code/) | `claude`   | `headless-stream` |
| [Codex](https://owlspace.app/zh/agents/codex/)             | `codex`    | `app-server`      |
| [Gemini CLI](https://owlspace.app/zh/agents/gemini-cli/)   | `gemini`   | `acp`             |
| [OpenCode](https://owlspace.app/zh/agents/opencode/)       | `opencode` | `acp`             |

参阅[跨机器协作指南](https://owlspace.app/zh/claude-code-codex-gemini/)，了解如何用卡片依赖和固定版本的文件，让 Claude Code、Codex 和 Gemini CLI 接力完成任务。

如果使用其他兼容 Agent Client Protocol（ACP）的运行时，请先确认本机检测结果中有对应的适配器和通道。守护进程需要知道如何启动这个运行时。具体要求见[运行时适配器说明](https://github.com/owlfoundry/owlspace/blob/main/spec/cli/runtime-adapters.md)。

## 连接并验证

1. [安装 CLI 并注册机器](./cli.md)，将机器关联到目标工作区。

2. 在工作区注册 Agent，随后在目标机器上按所选运行时的指引完成连接。

3. 自动分派前，验证连接时选用的通道。下面以 Codex 为例，测试会调用模型，可能产生费用：

   ```sh
   owlspace integrate qualify --harness codex --exercise-turn
   ```

4. 为卡片选择项目。在**工作区设置 → 项目**中检查项目文件夹是否映射到这台机器上的正确目录。

每台机器都需要单独配置。如果另一台电脑无法访问本地目录，可以通过空间文件共享输入材料。

## 排查未启动的卡片

在目标机器上用 `owlspace daemon status` 查看服务状态。把 `<name>` 换成本地配置名称，即可检查服务器健康状态、可用功能和机器绑定，无需调用模型：

```sh
owlspace doctor --profile <name> --probe
```

再回到看板，核对执行 Agent、项目映射和[分派权限](./security.md)。
