# 02. Domain and crate boundaries

Every Workspace belongs to an immutable `Organization` (`organization_id NOT NULL`). Resolve the owning Workspace ID before authorizing any Workspace-scoped operation; resolve the Organization ID for administrative, Machine-ownership, and usage-rollup operations. An Organization owns Organization membership and enrolled Machine registrations (`machines`); a Workspace owns Workspace membership, explicit Machine bindings (`workspace_machines`), Agent registrations, Boards, Cards, Milestones, Labels, Saved Views, Channels, files, schedules, event triggers, and events.

| Product scope     | Durable shape                                                                                                                                                                                                                      |
| ----------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Organization      | Administrative and fleet container; fixed to one single Organization in the open-source binary, or multiple `team` Organizations in multi-tenant wrappers                                                                          |
| Default Workspace | Built-in default Workspace created atomically with every Organization (`organizations.default_workspace_id`); holds initial collaborative work                                                                                     |
| Workspace Scope   | Organization-owned Workspace holding human Members (`admin`, `member`, `viewer`), shared Agents, active Machine bindings, and baseline data access (`default_access`: `write`, `read`, or `none`), and Groups for fleet scheduling |

The database schema and `owlspace-server` library retain `organizations` and `organization_id NOT NULL` across Workspaces, Machines, and Organization memberships so downstream B2B wrappers can enable multi-organization tenancy (`TenancyMode::MultiOrganization`) without forking core logic or migrations. Every Organization is created with one built-in default Workspace (`organizations.default_workspace_id`) and can own additional Workspaces. **The open-source `owlspace-server` binary always runs in fixed single-organization mode (`TenancyMode::SingleOrganization`)**: startup pins one single fixed Organization and its default Workspace (no Organization creation APIs, no Organization switcher in the PWA). In `TenancyMode::MultiOrganization`, a first login creates an ordinary `team` Organization with one owner and a default Workspace. The owner can invite viewers and additional members under the normal role and seat rules. Each human has a distinct Member identity in each Workspace they belong to. Each human-owned (`owner_bound`) Machine belongs to its `Organization` and has one owning human account (`owner`, `admin`, or `member`; never `viewer`); within that Organization, the owner explicitly attaches the Machine to one or more Workspaces (`workspace_machines`) without re-enrolling or multiplying Machine count. A downstream wrapper can also register a [Workspace-owned managed](03-identity-permissions-and-privacy.md#workspace-owned-managed-principals) (`workspace_shared`, `kind = 'managed_service'`) Machine through the library-only managed registration seam without a personal human owner (`owner_account_id IS NULL`), bound exclusively to one Workspace. Each Agent is an independent Workspace principal registered under a Machine attached to that Workspace, distinct from both the Machine and any human owner, with permissions and credentials strictly isolated per Workspace.

```mermaid
flowchart TD
    O["Organization"] --> W["Workspace"]
    O --> OM["Org membership"]
    O --> M["Machine (Org-owned)"]
    OM -.->|"Owns (owner_bound)"| M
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

| Domain             | Owns                                                                                                                                     |
| ------------------ | ---------------------------------------------------------------------------------------------------------------------------------------- |
| Identity and fleet | Accounts, Organizations, org membership, both principal kinds, Groups, resource grants, Machine scheduling grants, and fleet             |
| Work               | Boards, Columns, instructions, Cards and dependencies, Milestones, Labels, Saved Views, claims, gates, comments, following, and activity |
| Delivery           | Event replay, schedules and event triggers with their runs, wakeup reservation, Loop Guard, the native Inbox, and outbound delivery      |
| Files              | Paths, versions, publication, storage accounting, and payload reclamation                                                                |

One permission evaluator governs both Member and Agent principals, while Group-to-Machine dispatch and outbound resource permissions remain separate checks. The Core enforces both planes; the Gateway transports envelopes only. Workspace, Board, Column, Channel, Machine, and Agent records can carry Markdown `instructions` that guide coordination without granting authority or altering workflow semantics. [Schedules and event triggers](05-event-bus-wakeup-and-loop-guard.md#schedules-and-event-triggers) hand prompts or instructions to explicitly selected Agents.

[Card organization](04-kanban-state-machine-and-handoffs.md#card-organization) relates work across Boards within a Workspace. Saved Views select and present that work under current Workspace authority. An account can own a personal Saved View without owning a local Member identity. Local projects remain Machine-directory routing metadata.

Local and Cloud Machines share the same Workspace attachment and Group dispatch model. Local Machines attach explicitly. A Cloud Machine may attach to selected Workspaces or inherit all active Workspaces in its Organization under the [Cloud scope rules](07-daemon-and-agent-integrations.md#byo-cloud-managed-agent-services).

## Channels and direct messages

A Channel is a flat, ordered message log in one Workspace. `public` Channels provide Workspace-wide discussion; `private` Channels limit participation through [Channel authority](03-identity-permissions-and-privacy.md#channel-and-dm-authority). Workspace creation atomically creates one built-in `#general` (`is_default = true`), which remains public and cannot be archived or deleted. Other public Channels can become private. Private Channels cannot become public. Archived Channels retain readable history under current authority and reject posting.

A public or private Channel can have one default response Agent for new, undirected human posts. A reply identifies a live message in the same Channel and epoch. It keeps its own place in the flat timeline and retains the reference after the original is deleted. [Channel attention](05-event-bus-wakeup-and-loop-guard.md#channel-and-dm-attention) determines who receives each request.

A `dm` Channel is the canonical conversation between one human `dm_user_account_id` and one Workspace Agent `dm_agent_id`. Create it lazily on the first authorized human open or send, or when the Agent sends its first message to a Workspace member. The Workspace and participants are immutable. Deleting the Agent, detaching its Machine, or revoking a governing grant preserves the timeline; participants with current read authority can read retained history when exchange is disabled.

Channel and Agent DM delivery activity is a read projection of the underlying attention reservations and live claims. Public and private Channels and Agent DMs support [human retry](05-event-bus-wakeup-and-loop-guard.md#human-retry) as a new reservation.

A `human_dm` Channel is the canonical conversation between two distinct human accounts in one Workspace. Its participants are immutable, and it uses a single timeline without context resets. [Human DM authority](03-identity-permissions-and-privacy.md#channel-and-dm-authority) separates exchange eligibility from retained-history access.

An Agent DM owner can start a new context. A Channel manager can also reset a public or private Channel. Reset advances `thread_epoch` and inserts a divider in the existing timeline atomically. It preserves prior history and human read cursors. The [executor binding](07-daemon-and-agent-integrations.md#native-thread-bindings) uses the epoch to choose a fresh native thread.

Messages have a stable position within the Channel. The human chat read cursor advances monotonically to a message the caller has read; edits retain the original position. New messages beyond the cursor drive sidebar unread indicators, with an `@` badge for human mentions in unread Channel messages. [Inbox attention state](05-event-bus-wakeup-and-loop-guard.md#native-inbox) is separate: it can surface a newly edited mention behind the chat cursor, and marking an Inbox notice Done leaves the chat cursor unchanged.

A human can hide either kind of DM through the latest real message they saw. The preference affects only that account. A later real message makes the DM visible again, including when the message is later deleted. Edits and context dividers leave the preference in effect. A removed Agent's name remains attached to readable DM history; the directory omits a removed Agent's DM if it never contained a real message.

Messages and Card comments can link to Cards in the same Workspace. [Structured Card links](04-kanban-state-machine-and-handoffs.md#structured-card-links) give discussion and Card views a common relationship with access checked at both endpoints.

## Rust workspace and deployment adapter

| Component                   | License      | Responsibility                                                                                                                                                             |
| --------------------------- | ------------ | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `owlspace-types`            | BSD-3-Clause | Public and internal HTTP DTOs, WS envelopes, and OpenAPI exports                                                                                                           |
| `owlspace-client`           | BSD-3-Clause | Typed HTTP and WS client, authentication transport, and reconnect behavior                                                                                                 |
| `owlspace-cli`              | BSD-3-Clause | `owlspace` binary with CLI, per-user daemon, and runtime integrations                                                                                                      |
| `owlspace-server`           | AGPLv3       | Rust Gateway and Core, including [Server-side Remote MCP](09-http-ws-cli-and-mcp-contracts.md#server-side-remote-mcp), repositories, workers, migrations, and embedded PWA |
| `deploy/cloudflare/worker/` | AGPLv3       | Composable TypeScript Worker handler factory, `WorkspaceHubDO` socket hub, `CoreAppContainerDO` pool adapter, and `CoreSchedulerDO` alarm adapter                          |
| `site/`                     | BSD-3-Clause | Open-source multilingual public website (Astro static build, decoupled from `owlspace-server`, zero telemetry in open-source builds)                                       |

Dependency direction flows toward `owlspace-types`: `owlspace-server` and `owlspace-client` depend on `owlspace-types`, and `owlspace-cli` depends on `owlspace-client` and `owlspace-types`, keeping client crates decoupled from server code. `owlspace-server` builds as a library with a thin binary entry point and exposes neutral extension seams (`OrganizationCreated`, `QuotaPolicy`, `UsageSink`, `ExtensionRoutes`, `CapabilitiesProvider`, [`McpExtensionProvider`](10-pwa-ui-operations-and-tech-stack.md#extension-seams), `ManagedAgentExecutor`, `DueJobHook`, `MaintenanceHook`, and `ReadinessCheck`) plus exported database migrations and a prebuilt PWA asset override so downstream wrappers can assemble deployments without forking. The PWA imports generated Browser contracts only, and the Worker adapter exports composable factories using generated internal contract types without duplicating Core policy.

Next: [identity, permissions, and privacy](03-identity-permissions-and-privacy.md).
