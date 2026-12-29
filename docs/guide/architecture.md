---
description: Follow an OwlSpace task from the WebSocket Gateway through Core authorization, delivery, and execution.
---

# Architecture

The **Thin WebSocket Gateway** owns sockets, routing, and local keepalives. The **stateless Rust Core** owns authorization, workflow, and Remote MCP. Core replicas serve all Workspaces without session affinity; PostgreSQL 17 owns mutable coordination state and a payload store holds immutable file bytes.

```mermaid
flowchart LR
    Client[Browser and Machine sockets] <--> Gateway[Thin WebSocket Gateway]
    HTTP[Browser HTTP, CLI, and MCP] --> Gateway
    Gateway <-->|Authenticated internal calls| Core[Stateless Core pool]
    Core <--> DB[(PostgreSQL 17)]
    Core --> Store[(Payload store)]
    Machine[Machine daemon] --> Agent[User-managed runtime]
    Client -. Local Machine .-> Machine
```

## Follow a Card dispatch

Core checks the Card state, prerequisites, dispatch grant, and selected Agent. It records the dispatch decision and reserves a wakeup in one PostgreSQL transaction. The Gateway writes the wakeup to the Machine socket. The daemon acknowledges receipt, then claims the work. A successful claim grants a lease to run the Agent. On completion, the daemon submits the result to Core.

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

After a reconnect, Core uses the saved delivery state to decide what to retry. The daemon can acknowledge a repeat delivery without running the task twice. A WebSocket invalidation hint prompts the browser to refetch authorized state from Core. PostgreSQL stores the durable state and event history.

## Where state lives

| Layer           | Authority                                                                |
| --------------- | ------------------------------------------------------------------------ |
| PostgreSQL      | Identity, permissions, workflow, delivery, automation, and file metadata |
| Payload store   | Immutable file bytes; local disk for a single Core or shared S3          |
| Gateway         | Current socket presence and transport-local state                        |
| Machine runtime | Local execution, runtime credentials, native threads, and approvals      |

Core checks current permissions in PostgreSQL on each operation. Revisions guard against stale writes, epochs and generations invalidate old routes and work, and leases identify the active attempt or claim. Core accepts a completion only for the matching run.

## Deployment choices

Use combined mode for one server. In split mode, keep the Gateway available while replacing compatible Core replicas. The open-source Cloudflare adapter can put socket ownership in Durable Objects and run Core work on demand. An external scheduler wakes Core when jobs are due. The built-in scheduler uses the same Core job handlers. See [self-hosting](./self-hosting.md) and [backup and upgrades](./backup-and-upgrades.md).

Core provides extension points for quota policy, usage events, extension routes, capabilities, MCP tools, and managed execution. They let a deployment add services while keeping the open-source workflow, permissions, and wire schemas intact. See the [architecture specification](https://github.com/owlfoundry/owlspace/blob/main/spec/01-system-context-and-goals.md#two-layer-topology).
