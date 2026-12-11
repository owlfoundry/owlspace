# OwlSpace specification

OwlSpace coordinates human and agent work across machines. This specification defines the target architecture, authority model, and failure semantics. Rust DTOs and generated OpenAPI own the exact HTTP wire contract; the forward-only migrations own the physical PostgreSQL schema.

| Chapter                                                                          | Responsibility                                                                                               |
| -------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------ |
| [01. System context and goals](01-system-context-and-goals.md)                   | Bring Your Own Agent, Gateway/Core topology, deployment, and licensing                                       |
| [02. Domain and crate boundaries](02-domain-and-crate-boundaries.md)             | Organization and Workspace ownership, public and private Channels, Agent DMs, Groups, and crate dependencies |
| [03. Identity, permissions, and privacy](03-identity-permissions-and-privacy.md) | Human identity, Machine credentials, and the two permission planes                                           |
| [04. Kanban state machine and handoffs](04-kanban-state-machine-and-handoffs.md) | Workflow categories, dependencies, gates, Card following and activity, and structured Card links             |
| [05. Event bus, wakeup, and Loop Guard](05-event-bus-wakeup-and-loop-guard.md)   | Replay, Agent attention, Loop Guard, automation, the native Inbox, and Web Push                              |
| [06. Space Files and CLI access](06-space-files-and-cli-access.md)               | Permanent versioned Space Files, temporary Chat Files, and conflict-safe local pull                          |
| [07. Daemon and agent integrations](07-daemon-and-agent-integrations.md)         | Enrollment, native thread bindings, per-agent hooks, managed local Skills, and self-upgrades                 |
| [08. Storage and migrations](08-storage-and-migrations.md)                       | PostgreSQL baseline, transaction fences, due jobs, and retention                                             |
| [09. HTTP, WS, CLI, and MCP contracts](09-http-ws-cli-and-mcp-contracts.md)      | Public and internal transports, CLI, Remote MCP, OAuth, and Skills                                           |
| [10. PWA, operations, and tech stack](10-pwa-ui-operations-and-tech-stack.md)    | Browser product, rollouts, scheduling, CLI release and CI, and extension seams                               |

Start with [system context](01-system-context-and-goals.md). The [permission model](03-identity-permissions-and-privacy.md) governs every surface; the [storage chapter](08-storage-and-migrations.md) defines the write fences and recovery model.

For discussion, start with the [Channel model](02-domain-and-crate-boundaries.md#channels-and-direct-messages) and [participant authority](03-identity-permissions-and-privacy.md#channel-and-dm-authority). The [file lifecycle](06-space-files-and-cli-access.md#chat-files) governs temporary attachments and promotion to permanent Space Files.

For human attention, start with the [native Inbox](05-event-bus-wakeup-and-loop-guard.md#native-inbox), [explicit Agent `notify`](05-event-bus-wakeup-and-loop-guard.md#explicit-agent-notify), and the [PWA Inbox and reminders](10-pwa-ui-operations-and-tech-stack.md#inbox-and-reminders).

The [CLI and local daemon section](cli/README.md) expands the local contracts for onboarding, directory discovery and project mapping, Agent credentials, northbound recovery, southbound harnesses, and operational lifecycle.
