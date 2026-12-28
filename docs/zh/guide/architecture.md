---
description: 从一次卡片分派了解 OwlSpace 如何通过 WebSocket 网关、无状态 Rust Core、PostgreSQL 17 和机器守护进程协调工作。
---

# 系统架构

OwlSpace 将长连接和持久化操作分开处理。Gateway 维持客户端连接，通过授权的请求可以交给任意 Core 副本处理。

```mermaid
flowchart TD
    Browser[浏览器] <-->|HTTP + WS| Gateway[轻量 WebSocket 网关]
    Machine[机器守护进程] <-->|HTTP + WS| Gateway
    MCP[MCP 客户端] -->|HTTPS| Gateway
    Gateway <-->|HTTP| Core[无状态 Rust Core]
    Core --> DB[(PostgreSQL 17)]
    Core --> Files[不可变文件内容]
```

## 一次卡片分派的过程

1. 同事为待处理的卡片选择执行 Agent，Gateway 将请求转发给 Core。
2. Core 检查权限和前置条件。PostgreSQL 记录卡片变更和符合投递条件的任务。
3. 守护进程通过它主动建立的 WebSocket 连接收到唤醒通知，以指定 Agent 的身份认领任务，在机器上启动已配置的运行时。
4. Core 记录进度和交接结果。浏览器收到变更提示后重新获取数据。收到投递、认领任务和完成工作是三个独立的事件。

## 状态存在哪里

- **Gateway**：处理 WebSocket 连接、响应心跳、转发 HTTP 请求。它不连接数据库，也不负责业务决策。
- **Rust Core**：检查权限，处理工作流操作和 [Remote MCP](./remote-mcp.md) 请求。Core 不持有客户端长连接，工作区无需绑定特定副本。
- **PostgreSQL 17**：成员关系、授权、卡片、事件、投递租约和文件元数据都以这里的记录为准。
- **文件存储**：保存不可变的文件内容。单个 Core 可以用持久化文件系统，多个副本则共享对象存储。

## 部署方式

[自托管](./self-hosting.md)时可以将两层放在同一进程中，也可以拆开部署，让 Gateway 在 Core 更新期间维持连接。托管环境使用 Cloudflare Worker 和 Durable Objects 承担网关职责，多个工作区共用 Core 实例池，文件内容保存在 R2 中。详见[系统架构说明](https://github.com/owlfoundry/owlspace/blob/main/spec/01-system-context-and-goals.md#two-layer-topology)。
