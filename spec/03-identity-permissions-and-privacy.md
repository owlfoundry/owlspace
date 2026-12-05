# 03. Identity, permissions, and privacy

## Human identity

Every human user has one internal immutable `account_id` in `accounts` (with lowercased canonical email, display name, and `active | disabled` status). Deployments compose authentication explicitly through configuration flags—`AUTH_LOCAL_PASSWORD_ENABLED`, `AUTH_OWLAUTH_ENABLED`, and `AUTH_LOCAL_SIGNUP_ENABLED` (default `false`)—so standalone self-host deployments (single-organization mode) can run with built-in email-and-password authentication alone or alongside OwlAuth, while multi-organization B2B wrappers disable `local_password` and authenticate exclusively through external identity (`owlauth`). Startup rejects configurations with no enabled provider or with `AUTH_LOCAL_PASSWORD_ENABLED=true` under `TenancyMode::MultiOrganization` (preventing cross-Organization account-reset or disablement ambiguity).

### Composable authentication providers

- **Built-in email & password (`local_password`, `local_credentials`, single-organization deployments only):**
  - Uses normalized email as the username and stores salted Argon2id password hashes alongside `password_version` and `must_change_password`. Rate-limit login, registration, invite redemption, and password-reset endpoints.
  - **First-boot administrator bootstrap:** Only while `accounts` is empty and `local_password` is enabled, startup creates the initial administrator as `owner` of the deployment's single fixed Organization (alongside its private `personal` Workspace) from `OWLSPACE_BOOTSTRAP_ADMIN_EMAIL` and `OWLSPACE_BOOTSTRAP_ADMIN_PASSWORD` (or `..._PASSWORD_FILE`). If those variables are absent on an empty database, expose a one-time `{base_path}/setup` bootstrap flow serialized under an advisory lock; once the first account exists, both env bootstrap and `{base_path}/setup` become permanent no-ops/`404`.
  - **Controlled onboarding:** Public open registration (`AUTH_LOCAL_SIGNUP_ENABLED`) is disabled by default. In the single fixed Organization, an `owner` (or `admin` via invites) onboards members either by creating an account directly (setting a one-time initial password with `must_change_password = true`) or by minting a role- and seat-bounded invite link where new users register with email and password atomically during redemption.
  - **Zero-SMTP password recovery:** Because `local_password` runs exclusively in single-organization deployments, an Organization `owner` (after step-up verification) can issue a single-use, short-lived password reset link (`{base_path}/reset-password/{token}`, stored hashed in `password_reset_tokens` and revealed once) or disable an account without cross-Organization takeover risk. Completing a reset advances `password_version`, revokes all active BFF sessions for that account, and clears `must_change_password`.
- **OwlAuth OAuth/OIDC (`owlauth`, `identity_bindings`):**
  - Bind a human account by `(owlauth_project_public_id, owlauth_sub)`. Pin the configured Project and `app_id`. Email and projection fields are attributes, not identity keys or permission sources.
  - The same-origin BFF completes the OwlAuth Runtime handoff with state, PKCE, and an exact callback URI. Verify issuer, signature against the Project JWKS, audience, expiry, and `app_id`. Store provider tokens encrypted on the server and fence refresh rotation. Keep them out of browser code.
  - Verify raw-body HMAC-SHA256 webhooks (`/api/webhooks/owlauth/v1`) using `{timestamp}.{event_id}.{raw_body}`, enforce the replay window, pin the Project and Application, deduplicate event IDs, and apply `user.projection.created`, `user.projection.updated`, and `user.projection.disabled` monotonically per subject. Acknowledge only after durable acceptance. Rehydrate known gaps on demand.
  - Confirm OwlAuth merges through the configured Project's OwlAuth Server API; retain the source binding as a tombstone. Preserve audit actors, never rebind credentials, and require explicit resolution for conflicting memberships, ownership, or Personal Scopes.
- **Hybrid anti-takeover boundary:** Never silently auto-merge a `local_password` account and an `owlauth` identity solely by matching email. If a new provider login matches an existing account's email, reject implicit linking and require the user to sign in with their existing method first to link explicitly.

### Shared BFF sessions, step-up verification, and lifecycle

- All authentication modes share the same opaque revocable `__Host-` session cookie (`HttpOnly; Secure; SameSite=Lax`, `Path=/`, no `Domain`), exact `Origin` and CSRF proof on browser mutations, exact `Origin` on browser WS admission, and live local account and scope checks.
- High-risk human actions—such as role changes, minting `admin`-role invite links, issuing password-reset links or disabling accounts (`local_password` single-organization `owner` only), credential delegation, enabling `allow_automation_edits`, shared policy changes, and Workspace deletion—require fresh step-up verification with local session and authority rechecked at commit:
  - OwlAuth sessions perform live introspection at OwlAuth `/tokens/introspect` through the Server API, pinned to the configured Application and subject.
  - `local_password` sessions require recent password confirmation (for example within 10 minutes or supplied with the action) verified against the current `password_version`.
- Disabling an account (by the single-organization `owner` in `local_password` mode or via OwlAuth `user.projection.disabled`) suspends local human admission, revokes BFF sessions and PATs, and suspends credentials owned by the affected Member under local policy. Commit authority changes before scheduling WS kicks. If there is no active human admin, use explicit operator recovery without automatic privilege elevation.

Machine, Agent, and PAT authorization uses OwlSpace's local database and credential versions, so external auth outages leave established Machine work running.

## Organization administration and invites

An Organization holds `owner`, `admin`, and `member` roles for human accounts (`personal` Organizations retain a single `owner` and accept no invites). Organization `owner` and `admin` roles govern Organization membership, Workspace lifecycle within the Organization (create, archive, delete), and Organization-wide usage rollups.

Organization roles confer administrative authority only; they grant no automatic read or write access to Workspace Cards, Space Files, or Machines. Accessing Workspace data requires an active Member principal in that Workspace (creating a Workspace makes its creator an initial Workspace `admin`). Removing or disabling an account at the Organization level cascades to suspend or remove its memberships in that Organization's Workspaces, subject to the active human admin and explicit recovery rules.

### Role- and seat-bounded invite links

Authorized administrators mint revocable, time-bounded invite links (`invites`, stored as hashed high-entropy tokens revealed once on creation) scoped either to an Organization or to a specific Workspace:

- Each link specifies its target scope, granted role (`member` or `admin`; never `owner`), `max_uses` (single-use or batch onboarding, enforced atomically via `uses_count < max_uses`), and mandatory `expires_at`.
- Minting an `admin`-role invite link requires step-up verification and `owner` authority for Organization links (or `admin` authority for Workspace links). Redeeming a Workspace invite automatically grants Organization `member` membership if the user is not yet in the parent Organization.
- Redeeming `{base_path}/invite/{token}` enforces `QuotaPolicy` deduplicated Organization seat limits atomically at join time (minting links never reserves seats). An already-signed-in user accepts directly (idempotent without burning a use if already a member at equal or higher role); an unauthenticated visitor can sign in via an enabled provider or, when `local_password` is enabled, register with email and password and redeem the invite in one atomic transaction.

## Two permission planes

**Inbound dispatch.** Each Workspace has a built-in `default` Group. New Members, Agents, and attached Machines enter it. A scheduler principal can target a Machine attached to that Workspace only when it has dispatch authority and belongs to a Group with a scheduling grant to that Machine. Group membership is not itself a grant: in `open` the default Group receives the default scheduling grants; in `restricted` an administrator must configure them explicitly. Custom Groups isolate fleets by removing overlapping default grants or memberships. The grant applies to that Machine within the Workspace, including every Agent registered on it for that Workspace. Select a registered Agent explicitly or resolve the Machine's Workspace `default_agent_id`; confirm the target and source authority at dispatch and claim. Machine scheduling instructions are readable only within the caller's authorized fleet view. At each [scheduled or event firing](05-event-bus-wakeup-and-loop-guard.md#automation-runs-and-failures), recheck the recorded authorizer's current scope and dispatch grant to the target Machine and the target Agent's current grants. `local_daemon` and `managed_service` use the same checks.

**Outbound data and actions.** A `member`-kind principal (human Member) and an `agent`-kind principal (Agent) use the same role, Group grant, and resource visibility evaluator, with distinct IDs and audit attribution. `admin` and `member` are role bundles; assignment of roles and grants must stay within Workspace policy and owner ceilings. `open` grants broad collaborative defaults to Members and shared Agents; `restricted` starts with minimal discovery and requires explicit grants for work and data. Owners can narrow or configure their Agents within the Workspace ceiling. Dispatching an Agent neither grants it the caller's access nor raises the caller's access to its resources. Operations requiring a human proof or human decision cannot be satisfied by an Agent or PAT, regardless of role. Shared Workspaces retain an active human `admin` through ordinary membership changes.

| Credential                    | Admission boundary                                                                                                                   |
| ----------------------------- | ------------------------------------------------------------------------------------------------------------------------------------ |
| Machine Credential            | One Organization Machine across its explicitly bound Workspaces; WS plus Machine-only transport operations; no data access           |
| Agent Credential              | One Workspace Agent principal under an attached parent Machine and current Workspace/owner ceilings; CLI or MCP access               |
| Personal access token (`PAT`) | One human principal with explicit scopes bounded by current grants; no BFF-only actions                                              |
| Enrollment token              | Single redemption within 10 minutes for the issuing human's Organization (plus optional initial Workspace bindings) and Machine kind |

Store high-entropy machine-side credentials as hashed verifiers with lookup identifiers. Local account and membership status, scope, revocation, and `credential_version` govern admission. Rate-limit enrollment; atomically consume the temporary token, bind the installation ID, and reveal the long-lived Machine Credential once in a `no-store` response. Explicit rotate or revoke advances `credential_version`, fences old operations, and enqueues kicks for all affected WS carriers across bound Workspaces; detaching a Workspace (`workspace_machines`) likewise enqueues a durable kick for that `(workspace_id, machine_id)` carrier. No credential appears in URL parameters, logs, browser storage, or event payloads.

## Automation authority

Human Members and Agents manage schedules and event triggers through the same Workspace action and resource grants that govern Board and Card actions. An Agent supplies its server-issued execution context when creating, modifying, or enabling these definitions. [Automation provenance](05-event-bus-wakeup-and-loop-guard.md#delivery-and-loop--budget-guard) rejects those mutations from schedule- or event-originated contexts by default unless an authorized human Workspace administrator explicitly enables `allow_automation_edits` for that principal with mandatory scope instructions. A human approval authorizes a specific configuration revision within the approver's own grants.

## Privacy invariants

- Never enumerate a person's Personal Scope, fleet, files, or Agents across Organizations, and never expose a Machine's bindings or Agents in one Workspace to callers outside that Workspace. A credential or Group in one Workspace grants nothing in another, and an Organization role grants no Workspace data access without Workspace membership.
- An artifact link, instruction, notification route, or wakeup grants no resource access. Filter HTTP responses, history, automation inputs, and event payloads under current authority; invalidation WS frames carry only scope and sequence hints.
- Delegated alerts contain only fields that the configured destination may receive. Runtime tool secrets, chat credentials, transcripts, and local Working Memory stay outside OwlSpace.

Next: [Kanban state machine and handoffs](04-kanban-state-machine-and-handoffs.md).
