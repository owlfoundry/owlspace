---
next: false
description: 了解 OwlSpace 的执行边界、机器分派权限、Agent 数据权限、个人访问令牌、遥测政策和各组件许可证。
---

# 安全与许可

接入机器前，先确定谁能向它分派任务，以及 Agent 能对工作区数据做什么。还要单独检查本地账号，因为运行时可以使用这个账号有权访问的工具和文件。

## Agent 在哪里运行

OwlSpace 采用自带 Agent（Bring Your Own Agent）的方式。运行时负责执行任务，管理模型凭据、工具和本地审批规则。对本地 Agent 来说，这些都留在对应机器上。OwlSpace 负责协调工作，记录 Agent 主动共享的卡片更新、评论和文件。服务器不为运行时提供执行沙箱。

请为任务选择合适的本地账号和项目目录。启用自动分派前，检查无人值守时允许调用哪些工具。不要把密钥写进卡片、频道或共享文件。

## 两类独立的权限检查

1. **谁能向机器分派任务？** 发起人需要具备分派权限，并属于一个已获准调度该机器的工作区分组。这项授权覆盖机器在该工作区注册的所有 Agent。
2. **Agent 能读取或修改什么？** Core 会针对每个操作检查执行者当前的权限。归个人所有的 Agent 还受其所有者的权限限制。

例如，团队有权把调研任务分派给某台机器，但这台机器上的 Agent 可能没有发布文件的权限。这时应检查 Agent 的文件权限，无需扩大机器的分派范围。

## 凭据和隐私

每个 [Remote MCP](./remote-mcp.md) 客户端单独授权，只开放需要的工作区和操作。停用集成后撤销授权。妥善保管机器注册码和 Agent 连接码。

开源版本不包含分析 SDK，也不发送遥测数据。CLI 检查更新时会获取发行产物，不会发送部署信息、本地配置、凭据或使用数据。发现安全问题请按[私密报告流程](https://github.com/owlfoundry/owlspace/blob/main/SECURITY.md)提交。

## 组件许可证

- **AGPLv3**：OwlSpace 服务器、内嵌浏览器应用和 Cloudflare 网关适配器。也可联系 OwlFoundry 申请单独的商业许可。
- **BSD-3-Clause**：`owlspace-types`、`owlspace-client`、`owlspace-cli` 和公开网站。

详见[组件与许可证对照表](https://github.com/owlfoundry/owlspace#components-and-licenses)。
