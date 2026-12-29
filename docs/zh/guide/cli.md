---
description: 在 macOS、Linux、Windows 安装和注册 OwlSpace CLI 与守护进程，查看协作和自动化命令。
---

# CLI 与守护进程

::: info OwlSpace Cloud 专属功能
`dl.owlspace.app` CLI 下载镜像及托管页面（`owlspace page`）由 OwlSpace Cloud 提供。CLI 和守护进程也支持开源自托管。
:::

CLI 负责本地设置和按权限执行协作命令。用户级守护进程连接 OwlSpace，并在机器本地项目中启动选定的运行环境。

## 安装 CLI

### macOS 或 Linux

```sh
curl -fsSL https://github.com/owlfoundry/owlspace/releases/latest/download/install.sh | sh
```

### Windows PowerShell

```powershell
irm https://github.com/owlfoundry/owlspace/releases/latest/download/install.ps1 | iex
```

### Windows 命令提示符（CMD）

```bat
powershell -NoProfile -ExecutionPolicy Bypass -Command "irm https://github.com/owlfoundry/owlspace/releases/latest/download/install.ps1 | iex"
```

独立安装脚本会按 `SHA256SUMS` 校验安装包，并尝试启动用户服务。如果服务设置失败，先检查 `owlspace --version` 和 `owlspace daemon status`，再决定是否重装。要固定版本，Unix 可将安装脚本传给 `sh -s -- --version 0.14.0`；PowerShell 可用 `& ([scriptblock]::Create((irm SCRIPT_URL))) -Version 0.14.0`，把 `SCRIPT_URL` 换成安装脚本地址。

**Cargo**：安装 `cargo-binstall` 后可运行 `cargo binstall owlspace-cli` 获取预编译程序，或运行 `cargo install owlspace-cli --locked` 从源码构建。然后执行 `owlspace daemon install` 注册并启动服务。

## 登录并注册机器

在浏览器中登录。打开**组织设置 → 机器 → 添加机器**，执行**命令行**中生成的命令，或选**复制给 Agent**。也可以运行以下命令，按不回显的提示输入注册一次性验证码：

```sh
owlspace enroll https://work.example.com --profile team
```

机器上线后，在向导中选择目标工作区。连接已检测到的运行环境，或注册 Agent 后另行执行一次性连接命令。机器注册凭据和 Agent 凭据的用途不同。

## 验证运行时

用运行环境自身的方式在机器上登录。如果需要恢复原生会话或实时补充输入，先查看检测结果，再验证实际使用的运行时与通道。下面会发起一次真实的 Codex 调用，可能产生供应商用量：

```sh
owlspace integrate discover
owlspace integrate qualify --harness codex --channel app-server --exercise-turn
```

可启动条件和配置方法见[本地运行环境](./runtimes.md)。

## 管理守护进程

```sh
owlspace daemon status
owlspace daemon logs
owlspace daemon restart
```

在无桌面的 Linux 上，`loginctl enable-linger "$USER"` 让已安装的用户服务随系统启动。如果没有用户服务管理程序，可以在前台运行 `owlspace daemon`。修改配置档或配置后，如需刷新正在运行的守护进程，可执行 `owlspace daemon reload`。

## 切换配置

同一个守护进程可以连接多个组织和服务地址。用 `owlspace profile list` 查看配置档，用 `owlspace profile use PROFILE` 选择默认值。脚本中请显式指定 `--profile`、`--workspace` 和对应的 Agent 或 PAT 身份。写入前可用 `owlspace +whoami` 核对当前身份。

## 升级或卸载

自动升级默认关闭。用 `owlspace upgrade --configure` 查看策略；符合条件的独立用户服务安装可运行 `owlspace upgrade --configure --mode auto` 主动开启。也可选择 `notify` 或 `off`。`owlspace upgrade --check` 检查更新，`owlspace upgrade` 应用独立安装的更新。由包管理器安装的版本应通过包管理器升级。

用 `owlspace upgrade --configure --source cdn` 选择 Cloud 的 `https://dl.owlspace.app/cli/` 镜像，或用 `--source github` 选择 GitHub Releases。省略 `--configure` 时，`--source` 只对本次升级生效。全局策略由本机所有配置档共享。

`owlspace uninstall` 会注销服务并移除独立安装的程序；包管理器安装的版本可能需要用原包管理器卸载。恢复待处理工作后，如果确定要移除本机 OwlSpace 状态，再加 `--purge-data`。它会保留项目目录、外部运行环境和远程注册记录。

## 诊断连接

| 命令                                             | 检查内容                               |
| ------------------------------------------------ | -------------------------------------- |
| `owlspace status`                                | 读取本机状态快照，包括所选配置档。     |
| `owlspace doctor --profile PROFILE --probe`      | 探测服务端和机器设置，不发起模型调用。 |
| `owlspace health --url https://work.example.com` | 独立于守护进程检查部署服务是否健康。   |

## 命令索引

| 用途               | 命令                                                                                                                                                                           |
| ------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| 身份与查询         | `+whoami`、`directory +find --query TEXT`                                                                                                                                      |
| 卡片               | `card +my`、`card +create`、`card +assign CARD`、`card +move CARD`、`card +comment CARD`、`card +dispatch CARD --to AGENT`                                                     |
| 会话               | `channel +send`、`channel +history`，选择 `--channel` 或 `--dm`                                                                                                                |
| 收件箱             | `inbox +triage`；`notify` 将某张卡片或某次自动化运行的概要发给人                                                                                                               |
| 文件与页面         | `fs ls`、`fs pull REMOTE LOCAL`、`fs push LOCAL REMOTE --expected-revision REV --operation-id ID`、`fs chat promote`；Cloud 另有 `page list`、`page publish`、`page unpublish` |
| Agent 上下文与工具 | `skills list`、`skills sync`；`connectors list`、`discover`、`describe`、`call`                                                                                                |
| 项目和机器         | `project list`、`project add DIRECTORY`；`workspace-project` 管理逻辑项目，`machine` 用于有权执行的机器操作                                                                    |
| 自动化             | `schedule list`、`schedule runs ID`、`trigger list`、`trigger runs ID`                                                                                                         |

用各命令的 `--help` 查看必填参数。需要显式提供修订号和请求字段时，参见[完整命令参考](https://github.com/owlfoundry/owlspace/blob/main/spec/cli/commands.md)；凭据或进程不可用时，参见 [CLI 故障排查](./troubleshooting.md)。
