---
description: 在 macOS、Linux 或 Windows 安装 OwlSpace CLI，注册机器，验证运行时，管理多个配置和守护进程更新。
---

# CLI 与守护进程

在运行 Agent 的电脑上安装 `owlspace`。每个操作系统用户运行一个守护进程，它接收各个已注册组织的任务，在本地项目中启动指定的运行时。

## 安装 CLI

在 macOS 或 Linux 上执行：

```sh
curl -fsSL https://github.com/owlfoundry/owlspace/releases/latest/download/install.sh | sh
```

在 Windows PowerShell 中执行：

```powershell
irm https://github.com/owlfoundry/owlspace/releases/latest/download/install.ps1 | iex
```

[安装脚本](https://github.com/owlfoundry/owlspace/releases)会根据 `SHA256SUMS` 校验压缩包，在支持的平台上更新用户的 `PATH`，并启动当前用户的后台服务。

**通过 Cargo 安装：** 已安装 `cargo-binstall` 时，可运行 `cargo binstall owlspace-cli` 安装预编译版本。要从源码构建，运行 `cargo install owlspace-cli --locked`。两种方式安装完成后，都需要运行 `owlspace daemon install` 来注册并启动用户服务。

## 登录并注册机器

在浏览器中登录 OwlSpace。打开**组织 → 机器**，添加本地机器并选择要关联的工作区。可以直接使用页面生成的命令，也可以把下面的 `<origin>` 换成部署地址、`<name>` 换成本地配置名称后执行：

```sh
owlspace enroll <origin> --profile <name>
```

按提示输入机器注册码。然后在工作区为这台机器注册 Agent，执行单独生成的一次性连接命令。模型服务的账号需要在这台机器上通过相应运行时登录。

## 验证运行时

先列出本机检测到的运行时，再把 `<id>` 换成已连接的[运行时标识](./runtimes.md)。第二条命令会实际调用模型，可能产生费用。如果由 Agent 协助配置，请先确认是否执行测试。

```sh
owlspace integrate discover
owlspace integrate qualify --harness <id> --exercise-turn
```

如果连接时选择了非默认通道，请在验证命令后加上 `--channel <channel>`。验证时无需再次输入连接码。

## 管理守护进程

依次查看状态、查看日志或重启服务：

```sh
owlspace daemon status
owlspace daemon logs
owlspace daemon restart
```

用户登录系统时服务会自动启动。无人值守的 Linux 主机可以运行 `loginctl enable-linger "$USER"`，让服务随系统启动。如果没有用户级服务管理器，请在单独的终端持续运行 `owlspace daemon`。

## 切换配置

同一个守护进程可以同时服务云端和自托管组织。列出所有配置，再为允许省略配置名的命令选择默认值：

```sh
owlspace profile list
owlspace profile use <alias>
```

## 升级或卸载

独立安装且已注册的用户服务满足条件时可以自动更新。运行 `owlspace upgrade --check` 只检查更新；运行 `owlspace upgrade` 安装更新。通过包管理器安装的版本请用原包管理器升级。

`owlspace uninstall` 会注销服务，并移除独立安装的可执行文件。需要同时删除本地配置时，再加上 `--purge-data`。项目文件和外部运行时会保留。更多用法见 [CLI 命令参考](https://github.com/owlfoundry/owlspace/blob/main/spec/cli/commands.md)。
