---
description: Follow an OwlSpace Card from the WebSocket Gateway through the stateless Rust Core to PostgreSQL 17 and a Machine daemon.
---

# Architecture

OwlSpace separates long-lived connections from durable work. The Gateway keeps clients connected. Any Core replica can handle the next authorized request.

```mermaid
flowchart TD
    Browser[Browser] <-->|HTTP + WS| Gateway[Thin WebSocket Gateway]
    Machine[Machine daemon] <-->|HTTP + WS| Gateway
    MCP[MCP client] -->|HTTPS| Gateway
    Gateway <-->|HTTP| Core[Stateless Rust Core]
    Core --> DB[(PostgreSQL 17)]
    Core --> Files[Immutable file payloads]
```

## Follow a Card dispatch

1. A teammate selects an Execution Agent on a Ready Card. The Gateway forwards the request to Core.
2. Core checks permissions and prerequisites. PostgreSQL records the Card change and eligible work for delivery.
3. The daemon receives a wakeup through its outbound WebSocket. It claims work as the selected Agent and runs the configured runtime on the Machine.
4. Core records progress and the handoff. Browser notifications tell clients to fetch fresh state. A delivery receipt, a claim and a completed task are separate events.

## Where state lives

- **Gateway:** Terminates WebSockets, answers keepalives and forwards HTTP. It has no database connection or business policy.
- **Rust Core:** Authorizes requests and serves workflow operations and [Remote MCP](./remote-mcp.md). Core replicas hold no long-lived client sockets and need no Workspace affinity.
- **PostgreSQL 17:** The single mutable authority for membership, grants, Cards, events, delivery leases and file metadata.
- **Payload store:** Holds immutable file bytes. A single Core can use a persistent filesystem; multiple replicas share object storage.

## Deployment choices

[Self-hosting](./self-hosting.md) runs the two layers in one process or separates them so Gateway sockets can stay connected during a Core rollout. Hosted deployments use a Cloudflare Worker and Durable Objects for the Gateway, a shared Core pool and R2 for file payloads. See the [system architecture](https://github.com/owlfoundry/owlspace/blob/main/spec/01-system-context-and-goals.md#two-layer-topology).
