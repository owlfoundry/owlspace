# 02. Domain and crate boundaries

Every Workspace belongs to an immutable `Organization` (`organization_id NOT NULL`). Resolve the owning Workspace ID before authorizing any Workspace-scoped operation; resolve the Organization ID for administrative and usage-rollup operations. A Workspace owns membership, Machine and Agent registrations, Boards, Cards, files, schedules, event triggers, and events.

| Product scope   | Durable shape                                                                                                                        |
| --------------- | ------------------------------------------------------------------------------------------------------------------------------------ |
| Organization    | `personal` (1:1 owner container for a human account's Personal Scope) or `team` (administrative container holding shared Workspaces) |
| Personal Scope  | Private `personal` Workspace under the account's `personal` Organization, with one owner Member and no invites                       |
| Workspace Scope | `shared` Workspace under a `team` Organization, with human Members, shared Agents, and Workspace-specific access policy              |

The database schema and APIs support multiple Organizations in all deployments. Self-host can run with a single default `team` Organization (alongside each account's `personal` Organization) or create additional Organizations without code changes. Each human account has one primary Personal Scope, may belong to multiple `team` Organizations (`owner`, `admin`, or `member`), and receives a distinct Member identity in every joined Workspace. Each Agent is an independent Workspace principal registered under one Machine, distinct from both the Machine and its human owner. Each enrolled Machine belongs to one Workspace and has one owning Member; sharing one physical host across multiple Workspaces requires separate profiles and credential bindings, keeping host identity and display names isolated per Workspace.

```mermaid
flowchart TD
    O["Organization"] --> W["Workspace"]
    O --> OM["Org membership"]
    W --> G["Group"]
    W --> H["Member principal"]
    H -->|"Owns"| M["Machine"]
    M -->|"Registers"| A["Agent principal"]
    G <-->|"Machine access grant"| M
    H -->|"Group membership"| G
    A -->|"Group membership"| G
    W --> B["Board"]
    B --> C["Column"]
    C --> D["Card"]
```

| Domain             | Owns                                                                                                                           |
| ------------------ | ------------------------------------------------------------------------------------------------------------------------------ |
| Identity and fleet | Accounts, Organizations, org membership, both principal kinds, Groups, resource grants, Machine scheduling grants, and fleet   |
| Work               | Boards, Columns, instructions, Card revisions and content versions, dependencies, claims, gates, and activity                  |
| Delivery           | Event replay, schedules and event triggers with their runs, wakeup reservation, Loop & Budget Guard, and notification channels |
| Files              | Paths, versions, publication, storage accounting, and payload reclamation                                                      |

One permission evaluator governs both Member and Agent principals, while Group-to-Machine dispatch and outbound resource permissions remain separate checks. The Core enforces both planes; the Gateway transports envelopes only. Workspace, Board, Column, Machine, and Agent records can carry Markdown `instructions` that guide coordination without granting authority or altering workflow semantics. [Schedules and event triggers](05-event-bus-wakeup-and-loop-guard.md#schedules-and-event-triggers) hand prompts or instructions to explicitly selected Agents.

## Rust workspace and deployment adapter

| Component                   | License      | Responsibility                                                                                                                                    |
| --------------------------- | ------------ | ------------------------------------------------------------------------------------------------------------------------------------------------- |
| `owlspace-types`            | BSD-3-Clause | Public and internal HTTP DTOs, WS envelopes, and OpenAPI exports                                                                                  |
| `owlspace-client`           | BSD-3-Clause | Typed HTTP and WS client, authentication transport, and reconnect behavior                                                                        |
| `owlspace-cli`              | BSD-3-Clause | `owlspace` binary, daemon, runtime adapters, local MCP, and platform integrations                                                                 |
| `owlspace-server`           | AGPLv3       | Rust Gateway and Core modes, repositories, workers, migrations, and embedded PWA                                                                  |
| `deploy/cloudflare/worker/` | AGPLv3       | Composable TypeScript Worker handler factory, `WorkspaceHubDO` socket hub, `CoreAppContainerDO` pool adapter, and `CoreSchedulerDO` alarm adapter |

Dependency direction flows toward `owlspace-types`: `owlspace-server` and `owlspace-client` depend on `owlspace-types`, and `owlspace-cli` depends on `owlspace-client` and `owlspace-types`, keeping client crates decoupled from server code. `owlspace-server` builds as a library with a thin binary entry point and exposes neutral extension seams (`QuotaPolicy`, `UsageSink`, `ExtensionRoutes`, `CapabilitiesProvider`, `ManagedAgentExecutor`, `DueJobHook`, `MaintenanceHook`, and `ReadinessCheck`) plus exported database migrations and a prebuilt PWA asset override so downstream wrappers can assemble deployments without forking. The PWA imports generated Browser contracts only, and the Worker adapter exports composable factories using generated internal contract types without duplicating Core policy.

Next: [identity, permissions, and privacy](03-identity-permissions-and-privacy.md).
