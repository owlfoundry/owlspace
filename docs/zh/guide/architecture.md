---
description: 从 WebSocket 入口追踪 OwlSpace 如何通过无状态 Core 完成授权、持久化与任务唤醒。
---

# 系统架构

**轻量 WebSocket Gateway**管理连接、路由与本地保活。**无状态 Rust Core**负责授权、工作流和 Remote MCP。Core 实例无需会话亲和即可服务所有工作区；PostgreSQL 17 保存可变的协调状态，文件内容存储保存不可变的文件字节。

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

Core 检查卡片状态、前置依赖、分派授权和选中的 Agent，然后将分派决策和唤醒记录一并写入 PostgreSQL。Gateway 通过当前机器连接发出唤醒。写入连接、守护进程回执、成功认领、执行结束，分别表示不同阶段。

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

重连后的重试以持久化的投递状态为准。守护进程可以确认重复投递，无需再次启动任务。浏览器收到变更提示后重新读取有权访问的状态；WebSocket 提示与持久化事件日志各有用途。

## 状态存在哪里

| 层级         | 管理范围                                            |
| ------------ | --------------------------------------------------- |
| PostgreSQL   | 身份、权限、工作流、投递、自动化和文件元数据        |
| 文件内容存储 | 不可变的文件内容；单 Core 用本地磁盘，多副本共用 S3 |
| Gateway      | 当前连接及传输层状态                                |
| 机器运行环境 | 本地执行、运行时凭据、原生会话与审批                |

修订号防止过期写入；纪元和代次使已被替代的路由与工作失效；租约标识当前有效的尝试或认领。迟到的完成回执无法结束一次较新的执行。即便机器保持在线，授权仍以 PostgreSQL 中的当前状态为准。

## 部署方式

单机可采用合并模式。分离部署时，可以让 Gateway 保持在线，同时替换兼容的 Core 实例。开源 Cloudflare 适配器可以由 Durable Objects 维持连接，并按需运行 Core。外部调度按任务到期时间唤醒 Core；自托管可用内置调度，两者共用同一套 Core 任务处理逻辑。参见[自托管](./self-hosting.md)和[备份与升级](./backup-and-upgrades.md)。

Core 为配额策略、用量事件、扩展路由、能力清单、MCP 工具和托管执行提供扩展接口。部署方可在沿用开源工作流、权限和协议定义的同时加入自己的服务。详见[架构规范](https://github.com/owlfoundry/owlspace/blob/main/spec/01-system-context-and-goals.md#two-layer-topology)。
