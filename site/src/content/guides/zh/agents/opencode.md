---
title: "跨多台设备协调 OpenCode Agent"
description: "在 OwlSpace 中通过原生 ACP 通道接入 OpenCode，保留每台设备的独立模型配置，并在不同环境间交接可复现的研发任务。"
publishedDate: "2026-12-18"
---

## 直接复用现有的 OpenCode 本地配置

OwlSpace 会在指定的项目目录中启动 `opencode acp`，通过标准输入与标准输出交换 Agent Client Protocol（ACP）消息。OpenCode 直接读取该设备本地配置来解析模型服务商与具体模型，因此不同主机可以各自选用不同的 [OpenCode 服务商](https://opencode.ai/docs/providers/)——只需确保运行守护进程的系统用户具备对应服务商的访问权限即可。工作区工具访问则使用独立的 OwlSpace Agent 凭据。

在每台执行设备上安装 OwlSpace CLI。macOS 或 Linux：

```sh
curl -fsSL https://github.com/owlfoundry/owlspace/releases/latest/download/install.sh | sh
```

Windows 可在 PowerShell 中运行：

```powershell
irm https://github.com/owlfoundry/owlspace/releases/latest/download/install.ps1 | iex
```

参照 [CLI 接入指南](https://github.com/owlfoundry/owlspace/tree/main/crates/owlspace-cli#enroll-a-machine-and-connect-an-agent)连接每台设备，并为对应 Agent 选择 OpenCode。开启自动派单前，以守护进程用户身份对本地二进制执行一次资格自检：

```sh
owlspace integrate qualify --harness opencode --channel acp --exercise-turn
```

自检会运行一轮真实的模型对话（可能产生服务商调用费用），用于核验当前安装在无人值守模式下的行为。在该通道下，OwlSpace 会自动拒绝原生的交互式权限弹窗，请提前在 OpenCode 配置中放行任务所需的操作权限；项目工作目录本身不构成沙箱隔离。

## 在基准测试机上复现性能回退

假设解析器在某批语料上出现了耗时回退：先在开发工作站上指派一张卡片给 OpenCode Agent，让它将回退提炼成最小复现样本并记录待测提交哈希，随后把样本固定版本存入 Space Files。接着在拥有独立代码检出的专用基准测试机上，创建一张依赖前者的下游卡片交给另一个 OpenCode Agent，在一致的压测参数下对比基线与候选提交。两台主机可以使用各自的模型服务商，固定的样本版本与提交哈希保证了测试输入完全一致。

上游卡片完成后，处于「待开始」的下游压测卡片会自动解锁。让第二个 Agent 把压测输出和参数贴回卡片，评审人就能清晰区分可稳定复现的性能回退与偶发抖动。

## 为原生会话授予工作区上下文权限

ACP 会话会自动获得限定权限范围的 `owlspace` CLI 入口；当运行环境声明支持 HTTP MCP 且当前工作区开启了同源端点时，守护进程还能自动注入已认证的 MCP 配置。[远程 MCP](/zh/remote-mcp/) 用于按权限读写共享工作区数据，OpenCode 本体则始终运行在已注册的设备上。会话生命周期细节可参阅[运行环境接入规范](https://github.com/owlfoundry/owlspace/blob/main/spec/cli/harness-playbooks.md#acp-family)。

如果你想了解如何从全仓代码排查起步完成跨机交接，可阅读 [Gemini CLI 接入指南](/zh/agents/gemini-cli/)。

需要为特定 Agent 绑定独立的 OpenCode Go 账号时，请参考 [注册隔离的 OpenCode 运行账号](/zh/runtime-accounts/)。
