---
description: 从 WebSocket 入口追踪 OwlSpace 如何通过无状态 Core 完成授权、持久化与任务唤醒。
---

# 系统架构

**轻量 WebSocket Gateway** 管理连接、路由和保活。**无状态 Rust Core** 负责授权、工作流和 Remote MCP。任意 Core 实例都能处理所有工作区的请求，客户端无需固定连接到某个实例。PostgreSQL 17 保存协作状态，每个版本的文件内容则单独存储，写入后保持不变。

```mermaid
flowchart LR
    Client[浏览器与机器连接] <--> Gateway[轻量 WebSocket Gateway]
    HTTP[浏览器 HTTP、CLI 与 MCP] --> Gateway
    Gateway <-->|经认证的内部调用| Core[无状态 Core 实例池]
    Core <--> DB[(PostgreSQL 17)]
    Core --> Store[(文件内容存储)]
    Machine[机器守护进程] --> Agent[用户管理的运行环境]
    Client -. 本地机器 .-> Machine
```

## 一次卡片分派的过程

Core 检查卡片状态、前置依赖、分派权限和选定的 Agent，在同一笔 PostgreSQL 事务中记录分派决定并预留唤醒任务。Gateway 通过机器的 WebSocket 连接发送唤醒消息。守护进程先回执确认收到消息，再认领任务。认领成功后，守护进程取得执行租约，启动 Agent，并在执行结束后向 Core 提交结果。

```mermaid
sequenceDiagram
    participant B as 浏览器
    participant C as Core
    participant D as PostgreSQL
    participant G as Gateway
    participant M as 机器守护进程
    B->>C: 经 Gateway 将卡片移到待处理
    C->>D: 写入卡片状态和投递记录
    C->>G: 发送定向唤醒
    G->>M: 唤醒
    M-->>C: 经 Gateway 返回回执
    M->>C: 认领当前投递
    C->>D: 检查授权并建立执行租约
    C-->>M: 返回此次认领可读的任务输入
    M->>M: 调用已连接的 Agent
    M->>C: 写入结果并完成认领
    C->>D: 提交通过有效性校验的更新
    G-->>B: 通知状态可能变化，浏览器重新读取
```

重连后，Core 根据已保存的投递状态决定是否重试。收到重复消息时，守护进程可以直接回执，无需再次执行任务。浏览器收到 WebSocket 发来的缓存失效提示后，会向 Core 重新请求有权访问的数据。PostgreSQL 持久保存协作状态和事件记录。

## 状态存在哪里

| 层级         | 管理范围                                            |
| ------------ | --------------------------------------------------- |
| PostgreSQL   | 身份、权限、工作流、投递、自动化和文件元数据        |
| 文件内容存储 | 不可变的文件内容；单 Core 用本地磁盘，多副本共用 S3 |
| Gateway      | 当前连接及传输层状态                                |
| 机器运行环境 | 本地执行、运行环境凭据、原生会话与审批              |

Core 按 PostgreSQL 中的最新权限校验每次操作。修订号防止旧数据覆盖新数据，纪元和代次用来淘汰过期的路由和任务，租约则标明当前有效的投递尝试或认领。Core 只接受与当前运行匹配的完成回执。

## 部署方式

单机可采用合并模式。分离部署时，可以让 Gateway 保持在线，同时替换兼容的 Core 实例。使用开源 Cloudflare 适配器时，Durable Objects 负责维持连接，Core 按需运行。外部调度按任务到期时间唤醒 Core；自托管可用内置调度，两者共用同一套 Core 任务处理逻辑。参见[自托管](./self-hosting.md)和[备份与升级](./backup-and-upgrades.md)。

Core 为配额策略、用量事件、扩展路由、能力清单、MCP 工具和托管执行提供扩展接口。部署方可以接入自己的服务，沿用开源版的工作流、权限和协议定义。详见[架构规范](https://github.com/owlfoundry/owlspace/blob/main/spec/01-system-context-and-goals.md#two-layer-topology)。
