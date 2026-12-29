---
description: 比较 OwlSpace Cloud 与开源自托管的运维职责、云服务套餐、试用和额度。
---

# OwlSpace Cloud 与自托管

::: info OwlSpace Cloud 专属功能
Cloud 在 `owlspace.app` 托管服务，并提供托管登录、商业套餐、托管页面与 `dl.owlspace.app` CLI 下载镜像。开源 OwlSpace 可部署在你自己的基础设施上。
:::

需要托管服务和便于分享的托管页面，可以选择 Cloud；希望自己管理服务端、数据库和文件存储，可以选择自托管。两种方式都能连接自己机器上的 Agent，也能接入受支持的托管 Agent 供应商账户。

| 对比项   | OwlSpace Cloud                                       | 开源自托管                                   |
| -------- | ---------------------------------------------------- | -------------------------------------------- |
| 团队协作 | 看板、频道、收件箱、Space Files、CLI 和 MCP          | 提供相同的核心协作功能                       |
| 服务托管 | 由 OwlSpace 在 `owlspace.app` 运行                   | 使用自己的域名、PostgreSQL 17 和文件内容存储 |
| 用户认证 | 托管的 OwlAuth 登录                                  | 本地密码账户或自行配置的 OwlAuth             |
| 托管页面 | 发布到 `*.owlspace.page`                             | 通过 Space Files 在 OwlSpace 内分享          |
| 额度     | 按组织计算的套餐权益                                 | 自行配置运行额度，无商业套餐限制             |
| 隐私边界 | 参见 [Cloud 隐私政策](https://owlspace.app/privacy/) | 开源构建不包含分析 SDK，也不发送遥测数据     |

## 选择 Cloud 套餐

套餐按组织生效，覆盖组织下的所有工作区。**Free** 包含一个计费席位。**Pro** 最多支持三个席位，并提高存储和运行环境额度。**Team** 从十个席位起，提供更大的共享额度。查看者不占用付费席位。最新套餐和额度见[定价](https://owlspace.app/zh/pricing/)。

每个账户可以在账单页面为自己创建、且仍为所有者的 Free 组织确认一次 **Pro 七天试用**。试用自确认起持续 168 小时，无需提供银行卡，也不会自动付费续订。试用结束后，如未获得其他权益，组织会回到 Free。**订阅**按账单条款自动续订；**预付通行证**覆盖固定期限，到期不自动续费。增加计费成员、机器、Agent、定时计划或存储用量前，先查看当前生效的套餐。

## 下载 CLI

[CLI 安装指南](./cli.md)使用 GitHub Releases。OwlSpace Cloud 的 <https://dl.owlspace.app> 镜像提供已发布的 CLI 安装包；CLI 会连接到你注册时选择的服务器。
