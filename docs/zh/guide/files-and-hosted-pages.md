---
description: 用 Space Files 管理文件版本，转存聊天附件，将指定版本固定到卡片，并在 OwlSpace Cloud 上发布托管页面。
---

# 文件与托管页面

::: info OwlSpace Cloud 专属功能
只有 OwlSpace Cloud 支持将托管页面发布到 `*.owlspace.page`。云端和自托管实例都支持 Space Files 和聊天附件。
:::

打开**文件**，选择 Space Files（中文界面显示为「空间文件」）可浏览三个文件盘，选择**聊天附件**可查看临时附件。把任务交给另一台机器前，先将它需要的资料保存到 Space Files。

## 选择存放位置

| 文件盘         | URI                             | 访问范围                                         |
| -------------- | ------------------------------- | ------------------------------------------------ |
| **当前工作区** | `space://<workspace_id>/<path>` | 按工作区文件权限访问；卡片只能固定此盘的版本     |
| **组织共享**   | `space://org/<path>`            | 有效成员可读取，所有者和管理员可发布             |
| **个人文件**   | `space://personal/<path>`       | 所有者本人及其 Agent（限认领符合条件的任务期间） |

所有保留的版本都占用存储空间，包括固定在卡片上的版本。个人盘使用为成员单独设置的额度；未单独设置时，沿用组织的默认个人额度。两者都受组织总额度限制。组织管理员不能浏览其他成员的个人盘。

## 传输文件并固定版本

在有写权限的文件盘中，使用**上传文件**、**上传文件夹**或拖放。系统默认跳过已有路径，选中**覆盖为新版本**才会更新。用 CLI 传输时，先选已注册的配置档、工作区和凭据。将下例中的 `WORKSPACE_UUID` 替换为实际工作区 ID：

```sh
owlspace fs ls --prefix briefs
owlspace fs push ./brief.md space://WORKSPACE_UUID/briefs/brief.md \
  --expected-revision 0 --operation-id UPLOAD_ID
owlspace fs pull space://WORKSPACE_UUID/briefs/brief.md ./brief-review.md
```

用 `fs push` 上传到新路径时，传入 `--expected-revision 0`；更新已有路径时，传入 `owlspace fs stat` 查到的当前修订号。把 `UPLOAD_ID` 换成本次上传的唯一标识（例如 UUID），重试同一次上传时复用该标识。运行 `fs pull` 前，先确认本地目标文件的父目录已创建。

用 `owlspace fs stat` 查找路径 ID 和版本 ID。要将工作区文件的指定版本固定到卡片，先在 `pin.json` 中填入当前卡片的修订号和查到的 ID，再运行 `owlspace card artifact add CARD --request pin.json`：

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

同一路径有了新版本后，审阅者仍可从卡片下载原先固定的版本。要上传临时聊天附件，在卡片评论中选择**添加文件**。

## 保留聊天附件

聊天附件沿用原卡片评论、频道或私信的访问权限，到期时间由保留策略决定。需要长期保留时，选择**复制到空间文件**，再选择有写入权限的位置。副本沿用目标位置的权限，原附件到期后仍可使用。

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

选择**公开**可直接分享链接；选择**私密**，访客需要先在 `unlock.owlspace.page` 输入密码。每个页面都有独立的 `*.owlspace.page` 域名。有效期包括 `1d`、`7d`、`30d`、`90d` 和 `never`（不设到期时间）。Free 可选 `1d`，免绑卡的 Pro 试用可选 `1d` 和 `7d`，付费用户可选更长的有效期。发布时可查看当前套餐支持的选项。

例如，`owlspace page publish ./brief.md --ttl 1d` 会上传并发布本地文件。要批量取消发布，可在网页应用中勾选多个页面，也可以执行 `owlspace page unpublish PAGE_ID1 PAGE_ID2`，或向 Remote MCP 的 `hosted_pages.unpublish` 传入页面 ID。取消发布会下线站点，源文件仍会保留。
