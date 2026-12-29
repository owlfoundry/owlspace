---
description: 比较 OwlSpace Cloud 与开源自托管的运维职责、云服务套餐、试用和额度。
---

# OwlSpace Cloud 与自托管

::: info OwlSpace Cloud 专属功能
OwlSpace Cloud 在 `owlspace.app` 提供托管登录、商业套餐和托管页面，并通过 `dl.owlspace.app` 提供 CLI 下载镜像。
:::

希望由 OwlSpace 维护服务或需要发布托管页面时，选择 Cloud。希望自己管理服务端、数据库和文件存储时，选择自托管。两种方式都能连接本地机器上的 Agent，也能通过已有的服务商账户接入云端 Agent。

| 对比项   | OwlSpace Cloud                                       | 开源自托管                                   |
| -------- | ---------------------------------------------------- | -------------------------------------------- |
| 团队协作 | 看板、频道、收件箱、Space Files、CLI 和 MCP          | 提供相同的核心协作功能                       |
| 服务托管 | 由 OwlSpace 在 `owlspace.app` 运行                   | 使用自己的域名、PostgreSQL 17 和文件内容存储 |
| 用户认证 | 托管的 OwlAuth 登录                                  | 本地密码账户或自行配置的 OwlAuth             |
| 托管页面 | 发布到 `*.owlspace.page`                             | 通过 Space Files 在 OwlSpace 内分享          |
| 额度     | 按组织计算的套餐权益                                 | 自行配置运行额度，无商业套餐限制             |
| 隐私边界 | 参见 [Cloud 隐私政策](https://owlspace.app/privacy/) | 开源构建不包含分析 SDK，也不发送遥测数据     |

## 选择 Cloud 套餐

一个套餐覆盖组织内的所有工作区。**Free** 包含一个计费席位。**Pro** 最多支持三个席位，并提高存储和运行环境额度。**Team** 从十个席位起，提供更大的共享额度。查看者不占用付费席位。最新套餐和额度见[定价](https://owlspace.app/zh/pricing/)。

如果你创建了一个 Free 组织并且仍是其所有者，可以在账单页面开启 **Pro 七天试用**。每个账户可试用一次，从确认时起算 168 小时，无需绑卡，也不会自动扣费。试用结束时，如果没有其他生效的权益，组织将自动回到 Free。

**订阅**按账单条款自动续费。**预付通行证**有固定期限，到期后自动失效。增加计费成员、机器、Agent、定时计划或存储用量前，先查看当前生效的套餐。

## 下载 CLI

[CLI 安装指南](./cli.md)默认从 GitHub Releases 下载安装包。OwlSpace Cloud 的 <https://dl.owlspace.app> 镜像提供已发布的 CLI 安装包；CLI 会连接到你注册时选择的服务器。
