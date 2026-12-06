# 02. Domain and crate boundaries

Every Workspace belongs to an immutable `Organization` (`organization_id NOT NULL`). Resolve the owning Workspace ID before authorizing any Workspace-scoped operation; resolve the Organization ID for administrative, Machine-ownership, and usage-rollup operations. An Organization owns Organization membership and enrolled Machine registrations (`machines`); a Workspace owns Workspace membership, explicit Machine bindings (`workspace_machines`), Agent registrations, Boards, Cards, files, schedules, event triggers, and events.

| Product scope   | Durable shape                                                                                                                                                              |
| --------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Organization    | Administrative and fleet container; fixed to one single Organization in the open-source binary, or `personal` + multiple `team` Organizations in multi-tenant wrappers     |
| Personal Scope  | Private `personal` Workspace for each human account (one owner Member, no invites, invisible to other members); lives under the fixed Organization in open-source binaries |
| Workspace Scope | `shared` Workspace holding human Members, shared Agents, explicit Machine bindings, and Workspace-specific access policy                                                   |

The database schema and `owlspace-server` library retain `organizations` and `organization_id NOT NULL` across Workspaces, Machines, and Organization memberships so downstream B2B wrappers can enable multi-organization tenancy (`TenancyMode::MultiOrganization`) without forking core logic or migrations. **The open-source `owlspace-server` binary always runs in fixed single-organization mode (`TenancyMode::SingleOrganization`)**: startup pins one single fixed Organization (no Organization creation APIs, no Organization switcher in the PWA, and no separate `personal` Organization containers). Every human account receives one private `personal` Workspace inside that deployment alongside any `shared` Workspaces they join, with a distinct Member identity in each Workspace. Each enrolled Machine belongs to its `Organization` and has one owning human account; within that Organization, the owner explicitly attaches the Machine to one or more Workspaces (`workspace_machines`) without re-enrolling or multiplying Machine count, while keeping Machines bound only to a Personal Workspace invisible to other members. Each Agent is an independent Workspace principal registered under a Machine attached to that Workspace, distinct from both the Machine and its human owner, with permissions and credentials strictly isolated per Workspace.

```mermaid
flowchart TD
    O["Organization"] --> W["Workspace"]
    O --> OM["Org membership"]
    O --> M["Machine (Org-owned)"]
    OM -->|"Owns"| M
    M <-->|"Explicit Workspace binding"| W
    W --> G["Group"]
    W --> H["Member principal"]
    M -->|"Registers per Workspace"| A["Agent principal"]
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
| `site/`                     | BSD-3-Clause | Open-source multilingual public website (Astro static build, decoupled from `owlspace-server`, zero telemetry in open-source builds)              |

Dependency direction flows toward `owlspace-types`: `owlspace-server` and `owlspace-client` depend on `owlspace-types`, and `owlspace-cli` depends on `owlspace-client` and `owlspace-types`, keeping client crates decoupled from server code. `owlspace-server` builds as a library with a thin binary entry point and exposes neutral extension seams (`QuotaPolicy`, `UsageSink`, `ExtensionRoutes`, `CapabilitiesProvider`, `ManagedAgentExecutor`, `DueJobHook`, `MaintenanceHook`, and `ReadinessCheck`) plus exported database migrations and a prebuilt PWA asset override so downstream wrappers can assemble deployments without forking. The PWA imports generated Browser contracts only, and the Worker adapter exports composable factories using generated internal contract types without duplicating Core policy.

Next: [identity, permissions, and privacy](03-identity-permissions-and-privacy.md).
