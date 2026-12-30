---
description: 在 macOS、Linux、Windows 安装和注册 OwlSpace CLI 与守护进程，查看协作和自动化命令。
---

# CLI 与守护进程

::: info OwlSpace Cloud 专属功能
`dl.owlspace.app` CLI 下载镜像及托管页面（`owlspace page`）由 OwlSpace Cloud 提供。CLI 和守护进程也支持开源自托管。
:::

用 CLI 配置本机并执行协作命令。守护进程以当前用户身份连接 OwlSpace，按 Agent 选择的工作文件夹启动运行环境。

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

在浏览器中登录 OwlSpace，打开**组织设置 → 机器 → 添加机器**。按**命令行**中的说明执行生成的命令，或选择**复制给 Agent**。也可以运行以下命令，在隐藏提示中输入一次性注册码：

```sh
owlspace enroll https://work.example.com --profile team
```

CLI 用一次性注册码换取机器凭据，守护进程通过该凭据验证身份。机器上线后，在向导中选择目标工作区。可以直接连接已检测到的运行环境，也可以先注册 Agent，再执行一次性连接命令，为这个工作区中的 Agent 配置专属凭据。

## 验证运行环境 {#验证运行时}

先在机器上登录要使用的运行环境。如果需要恢复原生会话或实时补充输入，请先查看检测结果，再验证实际使用的运行环境和通道。下例会发起一次真实的 Codex 调用，可能消耗服务商额度：

```sh
owlspace integrate discover
owlspace integrate qualify --harness codex --channel app-server --exercise-turn
```

启动条件和配置方法见[本地运行环境](./runtimes.md)。

## 管理守护进程

```sh
owlspace daemon status
owlspace daemon logs
owlspace daemon restart
```

在无桌面的 Linux 上，`loginctl enable-linger "$USER"` 让已安装的用户服务随系统启动。如果没有用户服务管理程序，可以在前台运行 `owlspace daemon`。修改配置档或本地设置后，运行 `owlspace daemon reload` 让守护进程重新加载配置。

## 切换配置档 {#切换配置}

同一个守护进程可以连接多个组织和服务地址。用 `owlspace profile list` 查看配置档，用 `owlspace profile use PROFILE` 选择默认配置档。脚本中请显式指定 `--profile`、`--workspace` 和对应的 Agent 或 PAT 身份。写入前可用 `owlspace +whoami` 核对当前身份。

## 升级或卸载

如果通过包管理器安装了 CLI，请用同一个包管理器升级或卸载。独立安装的版本可用 `owlspace upgrade --check` 检查更新，用 `owlspace upgrade` 安装更新。

自动升级默认关闭。运行 `owlspace upgrade --configure` 查看当前策略。如果独立安装的 CLI 已注册为用户服务且符合升级条件，可运行 `owlspace upgrade --configure --mode auto` 开启自动升级。还可以选择 `notify` 或 `off`。

用 `owlspace upgrade --configure --source cdn` 选择 Cloud 的 `https://dl.owlspace.app/cli/` 镜像，或用 `--source github` 选择 GitHub Releases。省略 `--configure` 时，`--source` 只对本次升级生效。全局策略由本机所有配置档共享。

`owlspace uninstall` 会注销服务并移除独立安装的程序。如果还要清除本机的 OwlSpace 数据，请先恢复待处理的工作，再加上 `--purge-data`。OwlSpace 状态目录之外的本地目录、外部运行环境和远程注册记录都会保留。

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
| 收件箱             | `inbox +triage`；`notify` 向收件箱发送一张卡片或一次自动化运行的摘要                                                                                                           |
| 文件与页面         | `fs ls`、`fs pull REMOTE LOCAL`、`fs push LOCAL REMOTE --expected-revision REV --operation-id ID`、`fs chat promote`；Cloud 另有 `page list`、`page publish`、`page unpublish` |
| Agent 上下文与工具 | `skills list`、`skills sync`；`connectors list`、`discover`、`describe`、`call`                                                                                                |
| 文件夹与机器       | `folder list`、`folder add DIRECTORY`、`folder remove DIRECTORY`；`machine` 用于有权执行的机器操作                                                                             |
| 自动化             | `schedule list`、`schedule runs ID`、`trigger list`、`trigger runs ID`                                                                                                         |

用各命令的 `--help` 查看必填参数。需要显式提供修订号和请求字段时，参见[完整命令参考](https://github.com/owlfoundry/owlspace/blob/main/spec/cli/commands.md)；凭据或进程不可用时，参见 [CLI 故障排查](./troubleshooting.md)。
