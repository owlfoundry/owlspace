# 03. Identity, permissions, and privacy

## Human identity

Bind a human account by `(owlauth_project_public_id, owlauth_sub)`. Pin the configured Project and `app_id`. Email and projection fields are attributes, not identity keys or permission sources.

- The same-origin BFF completes the OwlAuth Runtime handoff with state, PKCE, and an exact callback URI. Verify issuer, signature against the Project JWKS, audience, expiry, and `app_id`. Store provider tokens encrypted on the server and fence refresh rotation. Keep them out of browser code.
- Use an opaque revocable `__Host-` session cookie (`HttpOnly; Secure; SameSite=Lax`, `Path=/`, no `Domain`). Require exact Origin and CSRF proof for browser mutations, and exact Origin for browser WS admission. Read live local account and scope authority.
- High-risk human actions such as role changes, credential delegation, shared policy changes, and Workspace deletion require live human session introspection at OwlAuth `/tokens/introspect` through the Server API, pinned to the configured Application and subject, with local session and authority rechecked at commit.
- Verify raw-body HMAC-SHA256 using `{timestamp}.{event_id}.{raw_body}`, enforce the replay window, pin the Project and Application, deduplicate event IDs, and apply `user.projection.created`, `user.projection.updated`, and `user.projection.disabled` monotonically per subject. Acknowledge only after durable acceptance. Rehydrate known gaps on demand.
- Disablement suspends local human admission, revokes BFF sessions and PATs, and suspends credentials owned by the affected Member under local policy. Commit authority changes before scheduling WS kicks. Confirm merges through the configured Project's OwlAuth Server API; retain the source binding as a tombstone. Preserve audit actors, never rebind credentials, and require explicit resolution for conflicting memberships, ownership, or Personal Scopes. If there is no active human admin, use explicit operator recovery without automatic privilege elevation.

Machine, Agent, and PAT authorization uses OwlSpace's local database and credential versions, so OwlAuth outages leave established Machine work running. Because a quiet webhook stream cannot distinguish idle accounts from missed terminal projections, operators rely on dead-letter visibility and explicit reconciliation against OwlAuth.

## Organization administration

An Organization holds `owner`, `admin`, and `member` roles for human accounts (`personal` Organizations retain a single `owner` and accept no invites). Organization `owner` and `admin` roles govern Organization membership, Workspace lifecycle within the Organization (create, archive, delete), and Organization-wide usage rollups.

Organization roles confer administrative authority only; they grant no automatic read or write access to Workspace Cards, Space Files, or Machines. Accessing Workspace data requires an active Member principal in that Workspace (creating a Workspace makes its creator an initial Workspace `admin`). Removing or disabling an account at the Organization level cascades to suspend or remove its memberships in that Organization's Workspaces, subject to the active human admin and explicit recovery rules.

## Two permission planes

**Inbound dispatch.** Each Workspace has a built-in `default` Group. New Members, Agents, and Machines enter it. A scheduler principal can target a Machine only when it has dispatch authority and belongs to a Group with a scheduling grant to that Machine. Group membership is not itself a grant: in `open` the default Group receives the default scheduling grants; in `restricted` an administrator must configure them explicitly. Custom Groups isolate fleets by removing overlapping default grants or memberships. The grant applies to the entire Machine, including every registered runtime. Select a registered Agent explicitly or resolve the Machine's `default_agent_id`; confirm the target and source authority at dispatch and claim. Machine scheduling instructions are readable only within the caller's authorized fleet view. At each [scheduled or event firing](05-event-bus-wakeup-and-loop-guard.md#automation-runs-and-failures), recheck the recorded authorizer's current scope and dispatch grant to the target Machine and the target Agent's current grants. `local_daemon` and `managed_service` use the same checks.

**Outbound data and actions.** A `member`-kind principal (human Member) and an `agent`-kind principal (Agent) use the same role, Group grant, and resource visibility evaluator, with distinct IDs and audit attribution. `admin` and `member` are role bundles; assignment of roles and grants must stay within Workspace policy and owner ceilings. `open` grants broad collaborative defaults to Members and shared Agents; `restricted` starts with minimal discovery and requires explicit grants for work and data. Owners can narrow or configure their Agents within the Workspace ceiling. Dispatching an Agent neither grants it the caller's access nor raises the caller's access to its resources. Operations requiring a human proof or human decision cannot be satisfied by an Agent or PAT, regardless of role. Shared Workspaces retain an active human `admin` through ordinary membership changes.

| Credential                    | Admission boundary                                                                                                        |
| ----------------------------- | ------------------------------------------------------------------------------------------------------------------------- |
| Machine Credential            | One Workspace Machine; WS plus Machine-only transport operations; no principal data authority                             |
| Agent Credential              | One Agent principal under an active parent Machine and the current Workspace and owner ceilings; direct CLI or MCP access |
| Personal access token (`PAT`) | One human principal with explicit scopes bounded by current grants; no BFF-only actions                                   |
| Enrollment token              | Single redemption within 10 minutes for the issuing Member's Workspace and requested Machine kind                         |

Store high-entropy machine-side credentials as hashed verifiers with lookup identifiers. Local account and membership status, scope, revocation, and `credential_version` govern admission. Rate-limit enrollment; atomically consume the temporary token, bind the installation ID, and reveal the long-lived Machine Credential once in a `no-store` response. Explicit rotate or revoke advances `credential_version`, fences old operations, and enqueues a kick for affected WS carriers. No credential appears in URL parameters, logs, browser storage, or event payloads.

## Automation authority

Human Members and Agents manage schedules and event triggers through the same Workspace action and resource grants that govern Board and Card actions. An Agent supplies its server-issued execution context when creating, modifying, or enabling these definitions. [Automation provenance](05-event-bus-wakeup-and-loop-guard.md#delivery-and-loop--budget-guard) prohibits those actions from schedule- or event-originated contexts. A human approval authorizes a specific configuration revision within the approver's own grants.

## Privacy invariants

- Never enumerate a person's Personal Scope, fleet, files, or Agents through another Workspace. A credential or Group in one Workspace grants nothing in another, and an Organization role grants no Workspace data access without Workspace membership.
- An artifact link, instruction, notification route, or wakeup grants no resource access. Filter HTTP responses, history, automation inputs, and event payloads under current authority; invalidation WS frames carry only scope and sequence hints.
- Delegated alerts contain only fields that the configured destination may receive. Runtime tool secrets, chat credentials, transcripts, and local Working Memory stay outside OwlSpace.

Next: [Kanban state machine and handoffs](04-kanban-state-machine-and-handoffs.md).
