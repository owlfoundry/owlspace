---
description: 将 Claude Code、Codex、Gemini CLI、OpenCode 和 ACP Agent 接入 OwlSpace，验证运行能力并管理本地账户。
---

# 连接已有运行时

在运行 OwlSpace 守护进程的同一系统账户下安装运行环境并登录。在每台机器上运行 `owlspace integrate discover`，可列出已安装的入口及其可用通道，不会发起模型调用。

## 选择运行时

| 运行环境    | 运行时 ID 与通道                    | 原生会话与实时补充                                 |
| ----------- | ----------------------------------- | -------------------------------------------------- |
| Claude Code | `claude` / `headless-stream`        | 原生流式会话；在本机验证恢复和实时补充能力         |
| Codex       | `codex` / `app-server`              | 原生 app-server 会话；在本机验证恢复和实时补充能力 |
| Gemini CLI  | `gemini` / `acp`                    | ACP 会话；以当前安装版本的实测能力为准             |
| OpenCode    | `opencode` / `acp`                  | ACP 会话；以当前安装版本的实测能力为准             |
| 其他 ACP    | 从发现结果选择运行时 ID 和 ACP 入口 | 取决于适配器及会话协商出的能力                     |

Claude Code 还为符合条件的本地登录提供 `interactive-pty`；用它无人值守执行前要先试跑通过。自定义运行时参见[适配和启动指南](https://github.com/owlfoundry/owlspace/blob/main/spec/cli/harness-playbooks.md)。需要由供应商代为执行时，参见[云端运行环境](./cloud-agents.md)。

## 连接并验证

1. [注册并关联机器](./cli.md)。在工作区选择**添加 Agent**。机器支持时可选**自动连接**，也可以选**在终端连接**，执行生成的 `owlspace integrate connect` 命令。一次性连接码属于凭据。`--dry-run` 只预览选择，不写入凭据。

2. 如果需要恢复原生会话或实时补充输入，验证实际使用的通道。例如，在运行 Codex 的机器上执行：

   ```sh
   owlspace integrate qualify --harness codex --channel app-server --exercise-turn
   ```

3. 分派前检查项目对应的本地目录。更新本地运行环境后，重新检查验证结果，并在对应的集成范围中执行 `owlspace integrate sync`，刷新仍由集成管理且未被手动修改的文件。

试跑会在临时目录发起真实、有时间上限的模型调用，可能产生供应商用量。如果守护进程可管理运行时生命周期并识别已安装版本，受支持的结构化通道可以在尚未试跑时执行首轮。恢复原生会话和实时补充需要匹配的验证记录；在此之前，后续输入会排队。PTY 必须先通过试跑。去掉 `--exercise-turn` 可只查看已有结果，不调用模型。

## 配置运行环境和账户

在 Agent 的运行时设置中选择运行时、通道、模型和推理强度等可移植选项。显式本地覆盖优先，其次是工作区为 Agent 设置的值，最后才使用本机检测结果。可执行文件路径、启动参数和凭据都保存在机器上。

受支持的适配器需要指定原生账户或供应商路线时，可配置运行时账户槽位。适配器会在启动前确认所选身份；账户不兼容或无法验证时会暂停执行。用量界面展示最近一次有权查看的运行时记录；暂时无记录不会移除账户。参见[运行时账户支持矩阵](https://github.com/owlfoundry/owlspace/blob/main/spec/cli/harness-playbooks.md#runtime-account-support)。

## 排查未启动的卡片

在目标机器上运行 `owlspace daemon status` 和 `owlspace doctor --profile PROFILE --probe`。检查 Agent、运行环境、[项目映射](./projects-and-fleet.md)和发起人的分派授权。完整检查步骤见[故障排查](./troubleshooting.md)。
