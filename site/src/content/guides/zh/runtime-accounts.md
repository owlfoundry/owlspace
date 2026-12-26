---
title: "使用 OwlSpace 管理与隔离多个编码 Agent 账号"
description: "在多台设备上隔离并切换 Claude Code、Codex、OpenCode 等编码 Agent 登录账号，精确控制每个 OwlSpace Agent 可使用的账号槽位。"
tableLabel: "各运行环境的原生登录识别、隔离槽位注册与用量归属能力"
publishedDate: "2026-12-23"
---

把工作项目与个人项目的编码 Agent 账号分开管理，并在执行设备上精确指定每个 Agent 可以使用哪个账号。OwlSpace 既可以直接沿用设备现有的原生登录态，也可以将 Agent 绑定到经过核验的隔离账号槽位（slot）。所有服务商登录凭据始终留在本地设备上。

## 为什么终端 Shell 别名无法跨机生效

在个人终端里通过别名设置 `CLAUDE_CONFIG_DIR` 或 `CODEX_HOME` 虽然顺手，但后台守护进程启动运行环境时不会加载交互式 Shell 别名，而接手下游卡片的另一台设备也可能拥有完全不同的目录结构与默认登录账号。在每台需要隔离账号的设备上注册独立槽位后，原生登录、身份核验与实际派单执行都会锁定到同一份本地配置源。

## 在执行设备上注册隔离账号槽位

先在即将运行 Agent 的设备上，为已注册的配置文件开启运行账号管理。该功能默认关闭，因此不开启时 Agent 会直接继续沿用现有原生登录，无需重新认证。以下示例使用配置文件 `work` 与 [Codex](/zh/agents/codex/)；接入其他运行环境时，请换用下表列出的精确 `--provider` 参数值。

```bash
owlspace daemon runtime-accounts --profile work enable
owlspace daemon runtime-accounts --profile work prepare --provider codex
```

将 `prepare` 输出的 `slot_id` 填入变量 `slot`，登录你要隔离的目标账号，随后完成注册与命名。使用 MiniMax Code 时，请在 `login` 命令中附加 `--region cn` 或 `--region global`；使用 Kimi Code 与 Qwen Code 时，请先在原生交互终端内通过 `/login` 或 `/auth` 完成登录并退出，再执行注册。

```bash
slot='paste-slot-id-here'
owlspace daemon runtime-accounts --profile work login --slot "$slot"
owlspace daemon runtime-accounts --profile work register --slot "$slot"
owlspace daemon runtime-accounts --profile work label --slot "$slot" --name 'Work'
```

`register` 会核验账号绑定关系，核验通过后设备所有者即可看到该槽位（即使当前服务商暂未返回用量读数）。建议取一个简短的标签名，避免直接填入邮箱地址。对于 Codex 与 Kimi Code，在关联工作区拥有写权限的设备所有者也可以直接从浏览器发起设备码登录，跳转到服务商官方验证页完成授权后，守护进程会自动核验并发布新槽位；其余受支持的登录流程均在本地终端完成。

## 为 Agent 选择或切换账号策略

以设备所有者身份（且在 Agent 所在工作区具备写权限）打开该 Agent 的账号设置，保存以下两种策略之一：

- **跟随当前设备**（`native_default`）：直接使用运行环境当前的原生登录态。在 OwlSpace 外部切换了设备登录账号后，新派发的任务也会随之使用新账号。
- **隔离账号**（`managed`）：仅允许 Agent 使用显式授权的槽位，并从中选定当前生效的槽位。若未选定可核验的槽位，新任务将被阻止启动——即使配额耗尽，OwlSpace 也不会回退到原生默认登录，更不会在后台静默轮换到其他槽位。

切换策略或槽位仅对新准入的任务生效；已准入执行的任务会继续锁定在启动时记录的账号选择与代数（generation）上。需要更换账号时，请注册新槽位并显式授权选定。停用不再需要的槽位时可注销注册，其原生本地文件会保留在磁盘上：

```bash
owlspace daemon runtime-accounts --profile work unregister --slot "$slot"
```

## 哪些运行环境支持账号隔离？

「原生登录识别」用于检测设备现有的登录状态；「隔离槽位」用于核验可供 Agent 独立绑定的专属配置目录；「可归属用量」仅在 OwlSpace 能够把服务商额度信号明确对应到 Agent 实际使用的那个账号时才会展示。登录状态未知或暂无额度读数均不会误判为已登出。

| 运行环境（`--provider`）      | 原生登录识别                                  | 隔离槽位机制                                                                                                | 可归属用量读数                                            |
| ----------------------------- | --------------------------------------------- | ----------------------------------------------------------------------------------------------------------- | --------------------------------------------------------- |
| Codex (`codex`)               | `login status` 报告 ChatGPT 登录状态          | 独立文件目录 `CODEX_HOME`，通过全新 app-server 核验 ChatGPT 身份                                            | 账号速率窗口与剩余额度                                    |
| Claude Code (`claude`)        | `auth status` 确认本地 Claude.ai 登录态       | 每账号独立 `CLAUDE_CONFIG_DIR`，核验 Claude.ai 登录与无头流式调用；不含免密钥 Console、API Key 与交互式 PTY | 合格无头轮次返回的一方订阅限额                            |
| Kimi Code (`kimi-code`)       | 原生 Web `/auth` 确认托管默认账号             | 私有 `KIMI_CODE_HOME`，核验账号与托管模型路由                                                               | 可用时展示套餐窗口与加油包余额                            |
| Qwen Code (`qwen-code`)       | 执行轮次前未知                                | 面向含订阅 Qwen 账号的私有 `QWEN_HOME`，需经 `qwen serve` 与 ACP `qwen-subscription` 路由核验订阅用户信息   | 原生默认 ACP 耗尽与重置信号；托管槽位无需先采样即可注册   |
| MiniMax Code (`minimax-code`) | 未知                                          | 隔离原生配置下的分区云端 OAuth（`--region cn` 或 `--region global`）；OAuth 代数刷新或变更后需重新注册授权  | 无可归属订阅配额；`/usage` 仅报告单次会话用量             |
| Grok Build (`grok-build`)     | 合格默认路由上的原生用量或明确登出状态        | Unix 本地注册，使用私有 `GROK_HOME` 与面向 `grok-build-plan` 的私有 leader socket                           | 服务商返回时展示原生套餐配额与额度                        |
| OpenCode (`opencode`)         | 执行轮次前未知；需实时 ACP 路由与账号凭据佐证 | 私有服务端与 `OPENCODE_DB`，在 `opencode-go` 上绑定唯一 OpenCode OAuth 凭据；不含外部附加或自定义服务端     | Go 滚动、周度与月度限额；Console 消费金额无法唯一定位账号 |

### 仅支持原生登录用量汇报的运行环境

以下运行环境始终跟随设备当前的原生登录态；当受支持的调用路径返回明确的账号与配额证据时，同样可以在工作区汇总展示用量：

- **Antigravity**：识别原生用量或明确登出状态；通过 `agy usage --json` 读取模型组限额。
- **GitHub Copilot**：识别原生用量或明确登出状态；通过 SDK 读取有限套餐窗口（自带 API Key 调用除外）。
- **Kiro**：识别原生用量或明确登出状态；展示套餐与生效附加包限额（按量超额计费不计入余额）。
- **Qoder**：识别原生用量或明确登出状态；展示经核验的一方订阅与附加包窗口。
- **Trae**：执行轮次前登录态未知；当配套 app-server 核验通过受支持的 ACP 路由时，展示个人或企业 Agent Plan 额度。

## 隐私与权限边界

服务商凭据文件始终保存在对应的执行设备上。PostgreSQL 仅记录协调所需的不透明槽位注册信息及排序、策略修订号、派单锁定记录与上报的用量观测值，不保存本地服务商密钥。

只有设备所有者可以查看该设备的账号目录、Agent 的账号策略或最近一次核验通过的槽位 ID。开启 **向工作区共享用量**（`share_runtime_usage`）后，对 Agent 可见的工作区成员可以查看其用量摘要——该摘要不包含账号 ID、姓名、邮箱或任何外部标识符，也不会授予派单权限。关闭共享时，Agent 所有者与设备所有者依然可以查看用量。

更多技术细节可参阅[运行环境账号支持规范](https://github.com/owlfoundry/owlspace/blob/main/spec/cli/harness-playbooks.md#runtime-account-support)、[配置文件与 CLI 控制规范](https://github.com/owlfoundry/owlspace/blob/main/spec/cli/profiles-and-daemon.md#runtime-account-management)、[账号选择与用量归属规范](https://github.com/owlfoundry/owlspace/blob/main/spec/07-daemon-and-agent-integrations.md#runtime-accounts-and-usage)以及[运行账号权限模型](https://github.com/owlfoundry/owlspace/blob/main/spec/03-identity-permissions-and-privacy.md#runtime-account-authority)。
