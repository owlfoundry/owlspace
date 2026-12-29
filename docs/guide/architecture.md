---
description: Follow OwlSpace from WebSocket ingress through stateless Core authorization to PostgreSQL, wakeup delivery and managed deployment.
---

# Architecture

The **Thin WebSocket Gateway** owns sockets, routing and local keepalives. The **stateless Rust Core** owns authorization, workflow and Remote MCP. Core replicas serve all Workspaces without session affinity; PostgreSQL 17 owns mutable coordination state and a payload store holds immutable file bytes.

```mermaid
flowchart LR
    Client[Browser and Machine sockets] <--> Gateway[Thin WebSocket Gateway]
    HTTP[Browser HTTP, CLI and MCP] --> Gateway
    Gateway <-->|Authenticated internal calls| Core[Stateless Core pool]
    Core <--> DB[(PostgreSQL 17)]
    Core --> Store[(Payload store)]
    Machine[Machine daemon] --> Agent[User-managed runtime]
    Client -. Local Machine .-> Machine
```

## Follow a Card dispatch

Core checks Card state, prerequisites, the dispatch grant and the selected Agent. It records the governing decision and wakeup reservation in PostgreSQL together. The Gateway offers the wakeup over the current Machine connection. A socket write, daemon receipt, successful claim and execution completion each answer a different question.

```mermaid
sequenceDiagram
    participant B as Browser
    participant C as Core
    participant D as PostgreSQL
    participant G as Gateway
    participant M as Machine daemon
    B->>C: Move Card to Ready via Gateway
    C->>D: Persist Card and delivery reservation
    C->>G: Offer targeted wakeup
    G->>M: Wakeup
    M-->>C: Receipt via Gateway
    M->>C: Claim current delivery
    C->>D: Validate grant and start run lease
    C-->>M: Claim-scoped delivery input
    M->>M: Run connected Agent
    M->>C: Write result and complete claim
    C->>D: Commit fenced update
    G-->>B: Invalidation hint, browser refetches
```

After reconnect, durable delivery state governs retries. A daemon can acknowledge a repeated attempt without launching duplicate work. The browser refetches authorized state after an invalidation hint; a WebSocket hint is not the durable event log.

## Where state lives

| Layer           | Authority                                                               |
| --------------- | ----------------------------------------------------------------------- |
| PostgreSQL      | Identity, permissions, workflow, delivery, automation and file metadata |
| Payload store   | Immutable file bytes; local disk for a single Core or shared S3         |
| Gateway         | Current socket presence and transport-local state                       |
| Machine runtime | Local execution, runtime credentials, native threads and approvals      |

Revisions protect against stale writes. Epochs and generations fence superseded routes and work; leases identify the currently valid attempt or claim. A delayed completion cannot settle a newer run. PostgreSQL-backed authorization remains authoritative even when a Machine stays connected.

## Deployment choices

Use combined mode for one server. In split mode, keep the Gateway available while replacing compatible Core replicas. The open-source Cloudflare adapter can put socket ownership in Durable Objects and run Core work on demand. External scheduling wakes Core at due deadlines instead of polling; the same Core job handlers serve self-hosted internal scheduling. See [self-hosting](./self-hosting.md) and [backup and upgrades](./backup-and-upgrades.md).

Core extension seams cover quota policy, usage events, extension routes, capabilities, MCP tools and managed execution. They let a deployment add services while keeping the open-source workflow, permissions and wire schemas intact. See the [architecture specification](https://github.com/owlfoundry/owlspace/blob/main/spec/01-system-context-and-goals.md#two-layer-topology).
