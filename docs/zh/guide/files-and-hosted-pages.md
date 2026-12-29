---
description: 分享版本化 Space Files、转存临时聊天附件、固定卡片的文件版本，并在 OwlSpace Cloud 上发布托管页面。
---

# 文件与托管页面

::: info OwlSpace Cloud 专属功能
开源自托管和 OwlSpace Cloud 都支持 Space Files 与聊天附件。发布到 `*.owlspace.page` 的托管页面是 OwlSpace Cloud 功能。
:::

打开**文件**，从三个盘查找长期保留的文件，或选**聊天附件**查看临时附件。把任务交给另一台机器之前，先将需要长期保留的资料放入 Space Files。

## 选择存放位置

| 文件盘         | URI                             | 访问范围                                       |
| -------------- | ------------------------------- | ---------------------------------------------- |
| **当前工作区** | `space://<workspace_id>/<path>` | 按工作区文件权限访问；卡片只能固定此盘的版本   |
| **组织共享**   | `space://org/<path>`            | 在职成员可读取，所有者和管理员可发布           |
| **个人文件**   | `space://personal/<path>`       | 文件所有者及符合条件、正在处理认领的自有 Agent |

所有仍保留的版本都计入存储，包括卡片固定的版本。个人盘优先使用单独设置的成员额度，未设置时使用组织的个人盘默认额度，同时受组织总额度限制。组织管理员不能浏览其他成员的个人盘。

## 传输文件并固定版本

在有写权限的文件盘中，使用**上传文件**、**上传文件夹**或拖放。系统默认跳过已有路径，选中**覆盖为新版本**才会更新。用 CLI 传输时，先选已注册的配置档、工作区和凭据。将下例中的 `WORKSPACE_UUID` 替换为实际工作区 ID：

```sh
owlspace fs ls --prefix briefs
owlspace fs push ./brief.md space://WORKSPACE_UUID/briefs/brief.md \
  --expected-revision 0 --operation-id UPLOAD_ID
owlspace fs pull space://WORKSPACE_UUID/briefs/brief.md ./brief-review.md
```

用 `fs push` 上传到新路径时，传入 `--expected-revision 0`；更新已有路径时，传入 `owlspace fs stat` 查到的当前修订号。把 `UPLOAD_ID` 换成本次上传的唯一标识（例如 UUID），重试同一次上传时复用该标识。`fs pull` 的本地目标若包含尚不存在的父目录，请先创建目录。

用 `owlspace fs stat` 查找路径 ID 和版本 ID。要固定工作区文件版本，运行 `owlspace card artifact add CARD --request pin.json`，在 `pin.json` 中填入当前卡片修订号和查到的 ID：

```json
{
  "expected_revision": 7,
  "title": "Brief used for review",
  "target": {
    "kind": "space_file",
    "path_id": "eaef8c6b-b975-47d5-b473-7db8e9610494",
    "version_id": "8a6866f0-425c-4fb8-b606-22efba89b83a"
  }
}
```

即使同一路径后来上传了新版本，审阅者仍可从卡片下载固定的版本。卡片评论中的**添加文件**会产生临时聊天附件，不会固定文件版本。

## 保留聊天附件

聊天附件沿用原卡片评论、频道或私信的访问权限，并依保留策略到期。需要长期保留时，选择**复制到空间文件**，再选择可写位置。副本按目标位置的权限访问，不随原附件过期。

## 在 OwlSpace Cloud 上发布

在可写的工作区文件盘中打开**托管页面**。可以发布 Markdown 报告、静态 HTML 文件，或带 `index.html` 的静态站点目录。每次发布生成一份快照，修改源文件后需要重新发布才能更新站点。

```mermaid
flowchart LR
    Chat[临时聊天附件] -->|复制到空间文件| Space[工作区 Space Files]
    Local[本地文件] <-->|CLI 下载或上传| Space
    Space -->|固定不可变版本| Card[卡片附件]
    Space -->|在 Cloud 发布快照| Page[托管页面]
    Page --> Open[公开链接]
    Page --> Locked[密码解锁]
```

发布为**公开**可直接分享链接；发布为**私密**则需要在 `unlock.owlspace.page` 输入密码。访客最终在页面独立的 `*.owlspace.page` 主机名下访问内容。有效期预设有 `1d`、`7d`、`30d`、`90d` 和 `never`（不设到期时间）。Free 可选择 `1d`，免绑卡的 Pro 试用可选择 `1d` 和 `7d`，付费权益可选择更长的有效期。以发布界面显示的可用选项为准。

例如，`owlspace page publish ./brief.md --ttl 1d` 会上传并发布本地文件。要批量取消发布，可在网页应用中勾选页面、执行 `owlspace page unpublish PAGE_ID1 PAGE_ID2`，或向 Remote MCP 的 `hosted_pages.unpublish` 传入页面 ID。取消发布会下线站点，源文件仍会保留。
