---
description: 将 Claude Code、Codex、Gemini CLI、OpenCode 和 ACP Agent 接入 OwlSpace，验证运行能力并管理本地账户。
---

# 连接已有运行环境 {#连接已有运行时}

在运行 OwlSpace 守护进程的同一系统账户下安装运行环境并登录。在每台机器上运行 `owlspace integrate discover`，可列出已安装的入口及其可用通道，不会发起模型调用。

## 选择运行环境 {#选择运行时}

| 运行环境    | 运行环境 ID 与通道                    | 原生会话与实时补充                                 |
| ----------- | ------------------------------------- | -------------------------------------------------- |
| Claude Code | `claude` / `headless-stream`          | 原生流式会话；在本机验证恢复和实时补充能力         |
| Codex       | `codex` / `app-server`                | 原生 app-server 会话；在本机验证恢复和实时补充能力 |
| Gemini CLI  | `gemini` / `acp`                      | ACP 会话；以当前安装版本的实测能力为准             |
| OpenCode    | `opencode` / `acp`                    | ACP 会话；以当前安装版本的实测能力为准             |
| 其他 ACP    | 从检测结果选择运行环境 ID 和 ACP 入口 | 取决于适配器和会话协商结果                         |

Claude Code 还为符合条件的本地登录提供 `interactive-pty`；用它无人值守执行前要先试跑通过。自定义运行环境参见[适配和启动指南](https://github.com/owlfoundry/owlspace/blob/main/spec/cli/harness-playbooks.md)。需要由服务商代为执行时，参见[云端运行环境](./cloud-agents.md)。

## 连接并验证

1. [注册并关联机器](./cli.md)。在工作区选择**添加 Agent**。机器支持时可选**自动连接**，也可以选**在终端连接**，执行生成的 `owlspace integrate connect` 命令。请妥善保管一次性连接码。可用 `--dry-run` 在写入凭据前预览所选配置。

2. 如果需要恢复原生会话或实时补充输入，验证实际使用的通道。例如，在运行 Codex 的机器上执行：

   ```sh
   owlspace integrate qualify --harness codex --channel app-server --exercise-turn
   ```

3. 分派前检查 Agent 的工作文件夹。Claude `interactive-pty` 最多可选一个，Claude `headless-stream` 和 Codex 可使用多个。其他运行环境的上限以文件夹编辑器为准。更新本地运行环境后，重新检查验证结果，并针对该集成执行 `owlspace integrate sync`，刷新仍由集成管理且未被手动修改的文件。

`--exercise-turn` 会在临时目录中发起一次有时间限制的真实模型调用，可能消耗服务商额度。若只想查看已有验证结果，运行 `qualify` 时省略 `--exercise-turn` 即可。

如果守护进程能管理运行环境的生命周期并识别已安装的版本，部分结构化通道在首次试跑前就可以执行首轮任务。后续输入会先排队，直到对应通道通过会话恢复或实时补充能力验证。PTY 通道必须先通过试跑。

## 配置运行环境和账户

在 Agent 设置中指定运行环境、通道、模型和推理强度。系统优先使用本地明确指定的值，其次是工作区为 Agent 设置的值，最后采用本机检测结果。可执行文件路径、启动参数和凭据都保存在机器上。

如需指定原生账户或服务商路由，可以为支持这一功能的适配器配置运行环境账户槽位。启动前，适配器会核对所选身份。账户不兼容或无法验证时，任务会暂停。用量界面显示你有权查看的最新记录，暂时缺少数据时仍会保留账户。参见[运行环境账户支持矩阵](https://github.com/owlfoundry/owlspace/blob/main/spec/cli/harness-playbooks.md#runtime-account-support)。

## 排查未启动的卡片

在目标机器上运行 `owlspace daemon status` 和 `owlspace doctor --profile PROFILE --probe`。检查 Agent、运行环境、[工作文件夹](./projects-and-fleet.md)和发起人的分派授权。完整检查步骤见[故障排查](./troubleshooting.md)。
