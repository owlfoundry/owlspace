# 02. Domain and crate boundaries

Resolve an immutable Workspace ID before authorizing any scoped operation. A Workspace owns membership, Machine and Agent registrations, boards, files, and events.

| Product scope   | Durable shape                                                                                                                |
| --------------- | ---------------------------------------------------------------------------------------------------------------------------- |
| Personal Scope  | Private `personal` Workspace with one owner Member and no invites; the owner's registered Agents can act within their grants |
| Workspace Scope | `shared` Workspace with human Members, shared Agents, and Workspace-specific access policy                                   |

Each human account has one primary Personal Scope and receives a distinct Member identity in every joined Workspace. Each Agent is an independent Workspace principal registered under one Machine, distinct from both the Machine and its human owner. Each enrolled Machine belongs to one Workspace and has one owning Member; sharing one physical host across multiple Workspaces requires separate profiles and credential bindings, keeping host identity and display names isolated per Workspace.

```mermaid
flowchart TD
    W["Workspace"] --> G["Group"]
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

| Domain             | Owns                                                                                                          |
| ------------------ | ------------------------------------------------------------------------------------------------------------- |
| Identity and fleet | Accounts, both principal kinds, Groups, resource grants, Machine scheduling grants, credentials, and presence |
| Work               | Boards, Columns, instructions, Card revisions, dependencies, claims, gates, and history                       |
| Delivery           | Event replay, routing intents, wakeup reservation, Loop & Budget Guard, and notification channels             |
| Files              | Paths, versions, publication, and payload reclamation                                                         |

One permission evaluator governs both Member and Agent principals, while Group-to-Machine dispatch and outbound resource permissions remain separate checks. The Core enforces both planes; the Gateway transports envelopes only. Workspace, Board, Column, Machine, and Agent records can carry Markdown `instructions` that guide coordination without granting authority or altering workflow semantics.

## Rust workspace and deployment adapter

| Component                   | License      | Responsibility                                                                                                                          |
| --------------------------- | ------------ | --------------------------------------------------------------------------------------------------------------------------------------- |
| `owlspace-types`            | BSD-3-Clause | Public and internal HTTP DTOs, WS envelopes, and OpenAPI exports                                                                        |
| `owlspace-client`           | BSD-3-Clause | Typed HTTP and WS client, authentication transport, and reconnect behavior                                                              |
| `owlspace-cli`              | BSD-3-Clause | `owlspace` binary, daemon, runtime adapters, local MCP, and platform integrations                                                       |
| `owlspace-server`           | AGPLv3       | Rust Gateway and Core modes, repositories, workers, migrations, and embedded PWA                                                        |
| `deploy/cloudflare/worker/` | AGPLv3       | Thin TypeScript Worker entry point, `WorkspaceHubDO` socket hub, `CoreAppContainerDO` pool adapter, and `CoreSchedulerDO` alarm adapter |

Dependency direction flows toward `owlspace-types`: `owlspace-server` and `owlspace-client` depend on `owlspace-types`, and `owlspace-cli` depends on `owlspace-client` and `owlspace-types`, keeping client crates decoupled from server code. The PWA imports generated Browser contracts only, and the Worker adapter uses generated internal contract types without duplicating Core policy.

Next: [identity, permissions, and privacy](03-identity-permissions-and-privacy.md).
