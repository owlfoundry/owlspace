# 01. System context and goals

OwlSpace coordinates work across humans, agents, and machines. The board records what should happen, who owns the next action, and what evidence supports the handoff. Durable Cards, events, and Space Files preserve those decisions across disconnects and service replacement. [Public and private Workspace Channels and Agent DMs](02-domain-and-crate-boundaries.md#channels-and-direct-messages) pair flat, lightweight discussion and Agent dispatch with Kanban.

## Bring Your Own Agent

Users enroll Machines (including local developer machines via `owlspace daemon` or user-connected external `managed_service` platforms such as Agent Foundation services) and register the Agent runtimes they already use. OwlSpace assigns work, routes bounded wakeups, records results, and provides scoped data access. The runtime owns execution, model credentials, tools, and local approvals. Deterministic dispatch, attention wakeups, schedules, and event triggers wake authorized Agents; the Agent interprets prompts and decides how to act through scoped operations. The Core records delivery, claim, and completion separately.

## Two-layer topology

```mermaid
flowchart LR
    UI["Browser PWA"] <-->|"HTTP and invalidation WS"| Edge["Layer 1: Thin WS Gateway"]
    Fleet["Enrolled Machines"] <-->|"Outbound WebSocket"| Edge
    Fleet -->|"Scoped Agent HTTP"| Edge
    Edge <-->|"Internal HTTP and public reverse proxy"| Core["Layer 2: Stateless Rust Core"]
    Core <-->|"Local password and/or OwlAuth"| Auth["Composable Human Auth"]
    Core --> PG["PostgreSQL 17"]
    Core --> Files["File payload store (direct presigned R2/S3)"]
```

The Gateway terminates WebSockets, answers local keepalives, forwards HTTP, and routes frames from socket metadata, with no business logic, database connections, or durable storage. The Core handles all authority and durable operations over stateless HTTP without holding long-lived client WebSockets, storing workflow, delivery, and recovery state in PostgreSQL and file bytes in the shared payload store. Browser invalidations serve as fetch hints; Machine receipts and PostgreSQL leases track delivery progress.

| Deployment | Layer 1                                                | Layer 2                                                                                                                                                           |
| ---------- | ------------------------------------------------------ | ----------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Cloudflare | `WorkspaceHubDO`, one hibernating WS hub per Workspace | Small stateless pool of `CoreAppContainerDO` replicas shared across Workspaces; lightweight `CoreSchedulerDO` for demand-driven alarms; managed PostgreSQL and R2 |
| Self-host  | `owlspace-server --mode gateway`                       | Same binary and image with `--mode core`; PostgreSQL and S3/MinIO or a persistent filesystem                                                                      |

Core rollouts leave Gateway sockets attached. Core replicas carry no Workspace affinity. Hosted deployments can scale Core capacity to zero when idle: `CoreSchedulerDO` wakes a replica for due work, and low-frequency maintenance (default every 6 hours) handles cleanup and recovery. Self-hosted deployments can replace Core instances independently or run `--mode all` in a single container. See [operations](10-pwa-ui-operations-and-tech-stack.md) for rollout and reconnect boundaries.

## Licensing and non-goals

The server, its PWA, and the Cloudflare Worker adapter are offered under AGPLv3 with a separate commercial licensing path. Public contracts and client-side integration tools use BSD-3-Clause. Self-host runs without external entitlement services or commercial plan limits. Open-source builds compile no analytics SDKs and send no telemetry. The [CLI upgrade check](07-daemon-and-agent-integrations.md#self-upgrade) fetches release artifacts without sending deployment, profile, credential, or usage data.

Out of scope: nested chat threads, prompt or transcript mirroring, browser agent runtimes, filesystem mounts, automatic memory extraction, hosted runtime management, native mobile apps, and built-in chat connectors (Lark/Feishu, Slack, Discord, Microsoft Teams). Human notifications enter the [native Inbox](05-event-bus-wakeup-and-loop-guard.md#native-inbox) with opt-in Web Push reminders. Signed HTTPS webhooks deliver subscribed Workspace events.

Next: [domain and crate boundaries](02-domain-and-crate-boundaries.md).
