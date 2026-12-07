# 03. Identity, permissions, and privacy

## Human identity

Every human user has one internal immutable `account_id` in `accounts` (with lowercased canonical email, display name, and `active | disabled` status). Deployments compose authentication explicitly through configuration flags—`AUTH_LOCAL_PASSWORD_ENABLED`, `AUTH_OWLAUTH_ENABLED`, and `AUTH_LOCAL_SIGNUP_ENABLED` (default `false`)—so standalone self-host deployments (single-organization mode) can run with built-in email-and-password authentication alone or alongside OwlAuth, while multi-organization B2B wrappers disable `local_password` and authenticate exclusively through external identity (`owlauth`). Startup rejects configurations with no enabled provider or with `AUTH_LOCAL_PASSWORD_ENABLED=true` under `TenancyMode::MultiOrganization` (preventing cross-Organization account-reset or disablement ambiguity).

### Composable authentication providers

- **Built-in email & password (`local_password`, `local_credentials`, single-organization deployments only):**
  - Uses normalized email as the username and stores salted Argon2id password hashes alongside `password_version` and `must_change_password`. Rate-limit login, registration, invite redemption, and password-reset endpoints.
  - **First-boot administrator bootstrap:** Only while `accounts` is empty and `local_password` is enabled, startup creates the initial administrator as `owner` of the deployment's single fixed Organization and `admin` of its `default` Workspace from `OWLSPACE_BOOTSTRAP_ADMIN_EMAIL` and `OWLSPACE_BOOTSTRAP_ADMIN_PASSWORD` (or `..._PASSWORD_FILE`). If those variables are absent on an empty database, expose a one-time `{base_path}/setup` bootstrap flow serialized under an advisory lock; once the first account exists, both env bootstrap and `{base_path}/setup` become permanent no-ops/`404`.
  - **Controlled onboarding:** Public open registration (`AUTH_LOCAL_SIGNUP_ENABLED`) is disabled by default. In the single fixed Organization, an `owner` (or `admin` via invites) onboards members either by creating an account directly (setting a one-time initial password with `must_change_password = true`) or by minting a role- and seat-bounded invite link where new users register with email and password atomically during redemption.
  - **Zero-SMTP password recovery:** Because `local_password` runs exclusively in single-organization deployments, an Organization `owner` (after step-up verification) can issue a single-use, short-lived password reset link (`{base_path}/reset-password/{token}`, stored hashed in `password_reset_tokens` and revealed once) or disable an account without cross-Organization takeover risk. Completing a reset advances `password_version`, revokes all active BFF sessions for that account, and clears `must_change_password`.
- **OwlAuth OAuth/OIDC (`owlauth`, `identity_bindings`):**
  - Bind a human account by `(owlauth_project_public_id, owlauth_sub)`. Pin the configured Project and `app_id`. Email and projection fields are attributes, not identity keys or permission sources.
  - The same-origin BFF completes the OwlAuth Runtime handoff with state, PKCE, and an exact callback URI. Verify issuer, signature against the Project JWKS, audience, expiry, and `app_id`. Store provider tokens encrypted on the server and fence refresh rotation. Keep them out of browser code.
  - Verify raw-body HMAC-SHA256 webhooks (`/api/webhooks/owlauth/v1`) using `{timestamp}.{event_id}.{raw_body}`, enforce the replay window, pin the Project and Application, deduplicate event IDs, and apply `user.projection.created`, `user.projection.updated`, and `user.projection.disabled` monotonically per subject. Acknowledge only after durable acceptance. Rehydrate known gaps on demand.
  - Confirm OwlAuth merges through the configured Project's OwlAuth Server API; retain the source binding as a tombstone. Preserve audit actors, never rebind credentials, and require explicit resolution for conflicting memberships, ownership, or `personal` Organizations.
- **Hybrid anti-takeover boundary:** Never silently auto-merge a `local_password` account and an `owlauth` identity solely by matching email. If a new provider login matches an existing account's email, reject implicit linking and require the user to sign in with their existing method first to link explicitly.

### Shared BFF sessions, step-up verification, and lifecycle

- All authentication modes share the same opaque revocable `__Host-` session cookie (`HttpOnly; Secure; SameSite=Lax`, `Path=/`, no `Domain`), exact `Origin` and CSRF proof on browser mutations, exact `Origin` on browser WS admission, and live local account and scope checks.
- High-risk human actions—such as role changes, minting `admin`-role invite links, issuing password-reset links or disabling accounts (`local_password` single-organization `owner` only), credential delegation, enabling `allow_automation_edits`, shared policy changes, and Workspace deletion—require fresh step-up verification with local session and authority rechecked at commit:
  - OwlAuth sessions perform live introspection at OwlAuth `/tokens/introspect` through the Server API, pinned to the configured Application and subject.
  - `local_password` sessions require recent password confirmation (for example within 10 minutes or supplied with the action) verified against the current `password_version`.
- Disabling an account (by the single-organization `owner` in `local_password` mode or via OwlAuth `user.projection.disabled`) suspends local human admission, revokes BFF sessions, Scoped PATs, pending PAT exchange codes, and MCP OAuth grants, and suspends credentials owned by the affected Member under local policy. Commit authority changes before scheduling WS kicks. If there is no active human admin, use explicit operator recovery without automatic privilege elevation.

Machine, Agent, PAT, and MCP OAuth authorization uses OwlSpace's local database and credential state. External identity provider outages leave established Machine work running.

## Organization administration and invites

An Organization holds `owner`, `admin`, `member`, and `viewer` roles for human accounts (`personal` Organizations in multi-tenant wrappers retain a single `owner` and accept no invites). Organization `owner` and `admin` roles govern Organization membership, Workspace lifecycle within the Organization (create, archive, delete), and Organization-wide usage rollups.

Organization roles confer administrative and seat-accounting authority only; they grant no automatic read or write access to Workspace Cards, Space Files, or Machines. Accessing Workspace data requires an active Member principal in that Workspace (creating an Organization makes its creator `admin` of its `default` Workspace; creating an additional Workspace makes its creator an initial Workspace `admin`). Removing or disabling an account at the Organization level cascades to suspend or remove its memberships in that Organization's Workspaces, subject to the active human admin and explicit recovery rules.

### Zero-seat read-only `viewer` role

`viewer` is a dedicated, strictly read-only role at both the Organization (`organization_members.role = 'viewer'`) and Workspace (`members.role = 'viewer'`) layers:

- **Zero seats, unlimited count:** Billable Organization seat checks (`QuotaPolicy`) count only active `organization_members` with `role IN ('owner', 'admin', 'member')`. Organization `viewer` memberships consume zero seats and have no seat cap.
- **Role ceiling across layers:** An Organization `viewer` may only hold Workspace role `viewer` within that Organization and cannot enroll or own Organization Machines or register Agents. Upgrading an Organization `viewer` to `member` or `admin` checks `QuotaPolicy` billable seat limits atomically under the Organization lock. Demoting a `member` or `admin` to Organization `viewer` atomically demotes all their Workspace memberships in that Organization to `viewer` (rejected if they are the last active human `admin` of a Workspace) and fences any write-scoped credentials or Machine ownership.
- **Strictly read-only ceiling:** Inside the unified RBAC evaluator, Workspace `viewer` is hard-capped to read actions only (viewing authorized Workspaces, Boards, Columns, Cards, version history, comments, activity, Space Files downloads, live Browser invalidation WS, and managing the viewer's own inbox read state/preferences). No Group grant, resource grant, or delegated credential scope can grant a `viewer` write actions (including Card comments or Blocking Gate resolution), Machine dispatch authority, or administrative access.

### Role- and seat-bounded invite links

Authorized administrators mint revocable invite links (`invites`, stored as hashed high-entropy tokens revealed once on creation) scoped either to an Organization or to a specific Workspace:

- Each link specifies its target scope, granted role (`viewer`, `member`, or `admin`; never `owner`), `max_uses` (enforced atomically via `uses_count < max_uses` when set), and `expires_at`.
- Links granting `member` or `admin` require explicit `max_uses` and `expires_at`. Links granting `viewer` may set `max_uses = NULL` (unlimited uses) and `expires_at = NULL` (valid until explicitly revoked) to support open read-only onboarding for signed-in visitors.
- Minting an `admin`-role invite link requires step-up verification and `owner` authority for Organization links (or `admin` authority for Workspace links). Redeeming a Workspace invite automatically grants Organization membership at `viewer` (for Workspace `viewer` invites) or `member` (for Workspace `member`/`admin` invites) if the user is not yet in the parent Organization, without downgrading an existing higher Organization role.
- Redeeming `{base_path}/invite/{token}` enforces `QuotaPolicy` deduplicated Organization seat limits atomically at join time for billable roles (`member`, `admin`; minting links never reserves seats, and `viewer` redemptions consume zero seats). An already-signed-in user accepts directly (idempotent without burning a use if already a member at equal or higher role); an unauthenticated visitor can sign in via an enabled provider or, when `local_password` is enabled, register with email and password and redeem the invite in one atomic transaction.

## Two permission planes and RBAC evaluator

All authorization checks run through one central `Authorizer` inside the active PostgreSQL transaction handle across three explicit action families—`OrgAction` (Organization administration, invites, Workspace lifecycle, Machine enrollment, billing), `WorkspaceAction` (`*Read`, `BoardWrite`, human-only `GoalWrite`, `CardWrite`, `CardComment`, `CardClaim`, `GateOpen`, human-only `GateResolve`, `FileWrite`, `AutomationWrite`, `WorkspaceManage*`), and `DispatchAction(machine_id, agent_id)`—in fixed precedence order:

1. **Admission:** Verify active account, active membership/principal, and current `credential_version` / `password_version` / session revocation state.
2. **Non-overridable ceilings:** Enforce `viewer` read-only ceiling, `agent` prohibition on human-only and BFF actions, Scoped PAT and MCP OAuth scope intersection and prohibition on BFF/step-up actions, Agent opt-in for `AutomationWrite` (`allow_automation_edits`), and fresh step-up verification on high-risk human actions.
3. **Plane and grant resolution:** Evaluate Organization role, Workspace policy (`open` vs `restricted`) plus explicit `resource_grants` and `group_machines`, and intersect Agent permissions with the owning human Member's current effective permissions.

**Inbound dispatch.** Each Workspace has a built-in `default` Group. New Members, Agents, and attached Machines enter it. A scheduler principal can target a Machine attached to that Workspace only when it has dispatch authority (never `viewer`) and belongs to a Group with a scheduling grant to that Machine. Group membership is not itself a grant: in `open` the default Group receives the default scheduling grants; in `restricted` an administrator must configure them explicitly. Custom Groups isolate fleets by removing overlapping default grants or memberships. The grant applies to that Machine within the Workspace, including every Agent registered on it for that Workspace. Select a registered Agent explicitly or resolve the Machine's Workspace `default_agent_id`; confirm the target and source authority at dispatch and claim. Machine scheduling instructions are readable only within the caller's authorized fleet view. At each [scheduled or event firing](05-event-bus-wakeup-and-loop-guard.md#automation-runs-and-failures), recheck the recorded authorizer's current scope and dispatch grant to the target Machine and the target Agent's current grants. `local_daemon` and `managed_service` use the same checks.

**Outbound data and actions.** A `member`-kind principal (human Member) and an `agent`-kind principal (Agent) use the same role, Group grant, and resource visibility evaluator, with distinct IDs and audit attribution. `admin`, `member`, and `viewer` are Workspace role bundles; assignment of roles and grants must stay within Workspace policy, Organization role ceilings, and owner ceilings. `open` grants broad collaborative defaults to `member`s and shared Agents and broad read-only visibility to `viewer`s; `restricted` starts with minimal discovery and requires explicit grants for work and data. Owners can narrow or configure their Agents within the Workspace ceiling. Dispatching an Agent neither grants it the caller's access nor raises the caller's access to its resources. Operations requiring a human proof or human decision cannot be satisfied by an Agent or delegated human token (Scoped PAT or MCP OAuth), regardless of role. Every Workspace retains an active human `admin` through ordinary membership changes.

| Credential                           | Admission boundary                                                                                                                   |
| ------------------------------------ | ------------------------------------------------------------------------------------------------------------------------------------ |
| Machine Credential                   | One Organization Machine across its explicitly bound Workspaces; WS plus Machine-only transport operations; no data access           |
| Agent Credential                     | One Workspace Agent principal under an attached parent Machine and current Workspace/owner ceilings; CLI or MCP access               |
| Scoped personal access token (`PAT`) | [Delegated human authority](#scoped-pats-and-exchange-codes) within one Organization, selected Workspaces, scopes, and API surface   |
| PAT exchange code                    | Single redemption within 10 minutes for a [pre-authorized Scoped PAT](#scoped-pats-and-exchange-codes)                               |
| MCP OAuth access token               | [Delegated human authority](#mcp-oauth-delegation) for the Remote MCP resource only                                                  |
| Enrollment token                     | Single redemption within 10 minutes for the issuing human's Organization (plus optional initial Workspace bindings) and Machine kind |

Store high-entropy machine-side credentials as hashed verifiers with lookup identifiers. Local account and membership status, scope, revocation, and `credential_version` govern admission. Rate-limit enrollment; atomically consume the temporary token, bind the installation ID, and reveal the long-lived Machine Credential once in a `no-store` response. Explicit rotate or revoke advances `credential_version`, fences old operations, and enqueues kicks for all affected WS carriers across bound Workspaces; detaching a Workspace (`workspace_machines`) likewise enqueues a durable kick for that `(workspace_id, machine_id)` carrier. No credential appears in URL parameters, logs, browser storage, or event payloads.

## Scoped PATs and exchange codes

A Scoped PAT binds one human account to one Organization, explicitly selected Workspaces within it, explicit read/write scopes, an optional expiry (`expires_at`), and a `surface` of `mcp_only` or `all`. Core checks live account status, Organization and Workspace memberships, and role and policy ceilings at issuance and on each call. `viewer` cannot delegate write scopes. A PAT's recorded grants only narrow current Member authority. The Organization binding limits tenancy; a Scoped PAT cannot authorize an Organization-level action without a Workspace scope, including an Organization-wide usage rollup. PATs cannot authorize BFF-only or step-up actions.

`mcp_only` is the default for fixed MCP API keys and MCP setup codes. It authorizes only `POST /api/mcp/v1` and is rejected on every other surface, including `/api/machine/v1/*`. `all` admits the PAT on both surfaces, subject to each operation's credential and authorization rules. Use distinct non-secret lookup prefixes for the two PAT surfaces so operators and secret scanners can distinguish them. Store only hashed verifiers and lookup identifiers; reveal the plaintext secret once in a `Cache-Control: no-store` response.

Direct PAT issuance and creation of a one-time exchange code require a BFF session, exact `Origin`, CSRF proof, and fresh step-up verification. Reveal the code once in a `Cache-Control: no-store` response. It binds the pre-authorized account, Organization, selected Workspaces, scopes, surface, and optional PAT expiry. The code itself authenticates redemption. Recheck the live account, memberships, role ceilings, and Workspace policy against the approved parameters. Consume the code and mint the PAT atomically; the caller cannot broaden or replace the pre-authorized parameters. An expired, cancelled, or consumed code cannot authorize redemption.

Revoking a Scoped PAT or MCP OAuth grant immediately bars further calls made with it. Durable schedules and event triggers remain governed by the [recorded authorizing principal's current grants](05-event-bus-wakeup-and-loop-guard.md#automation-runs-and-failures).

## MCP OAuth delegation

The [OAuth facade](09-http-ws-cli-and-mcp-contracts.md#oauth-21-for-remote-mcp) uses the shared BFF session and the same consent flow with each enabled provider (`local_password` or `owlauth`) in both tenancy modes. Provider availability follows [human identity configuration](#human-identity). Consent writes use exact Origin, CSRF, and the shared step-up policy for credential delegation. The browser session authenticates consent; Core issues its own MCP credentials.

A grant binds one account and OAuth client to one Organization and the selected Workspaces and read/write scopes. The human selects an Organization explicitly in `multi_organization`; `single_organization` uses the deployment's fixed Organization. Offer only the caller's active memberships and authorized Workspaces and scopes. Recheck each selected Workspace, its policy, and the role ceiling before approving or issuing a credential. `viewer` cannot delegate write scopes, and access to any other Organization or unselected Workspace requires separate authorization.

OAuth authorization uses the same Authorizer ceilings, scope intersection, live account and membership checks, revocation, and BFF/step-up exclusions as Scoped PATs. Core issues short-lived opaque access tokens and rotates opaque refresh tokens in a grant family. Each refresh rechecks current authority and can issue only scopes within consent and current grants. Reuse of a rotated refresh token revokes the entire family, including its access tokens. The human can inspect and revoke OAuth grants alongside Scoped PATs in [PWA credential settings](10-pwa-ui-operations-and-tech-stack.md#embedded-installable-pwa).

## Goal authority

Reading a [Goal](04-kanban-state-machine-and-handoffs.md#goals) uses the owning Board's read authority. This includes delegated credentials within their read scopes. Filter Goal IDs and titles from Card data, activity, and replay whenever the caller cannot read the Goal, including when viewing a cross-Board dependency. Filtering Cards by Goal requires read access to the Goal, and results remain subject to Card visibility.

Creating, editing, pausing, resuming, accepting, or cancelling a Goal requires `GoalWrite`. This action requires an active human `member`-kind principal using a BFF session with exact `Origin` and CSRF proof. Agent credentials, Scoped PATs, and MCP OAuth credentials cannot authorize it. Goal writes do not require additional step-up verification.

| Workspace role | `GoalWrite` authority                                                                                                                                                                 |
| -------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `viewer`       | None.                                                                                                                                                                                 |
| `admin`        | Requires Board read authority. Granted by default when the human can read the Board.                                                                                                  |
| `member`       | On Boards where the human has `BoardWrite` in an `open` Workspace. A `restricted` Workspace requires an explicit Board-scoped `GoalWrite` grant; `BoardWrite` alone does not suffice. |

Organization roles confer no Workspace access. [Linking a Card to a Goal](04-kanban-state-machine-and-handoffs.md#card-links) uses Card write authority, not `GoalWrite`.

## Automation authority

Creating, modifying, or enabling a schedule or event trigger requires `AutomationWrite` and the applicable resource and dispatch grants. For an Agent, it also requires that principal's static `allow_automation_edits` permission, which defaults to `false` and applies across all channels. An authorized human Workspace administrator enables it with fresh step-up verification and mandatory human-authored `instructions` that describe the permitted scope.

`AutomationWrite` and `allow_automation_edits` never grant `GoalWrite`. The edit opt-in does not govern an Agent's eligibility to run an existing schedule; firing and claim have their own admission rules. An Agent authorized to edit automation can change its prompt or cadence. An Agent authorized to edit the Board's `instructions` can change that guidance. Goal write protection leaves those deliberately granted permissions intact.

[Automation admission](05-event-bus-wakeup-and-loop-guard.md#schedules-and-event-triggers) applies quota, notice, and `restricted` Workspace approval rules. A human approval authorizes only the specific configuration revision under the approver's own grants.

## Privacy invariants

- Never enumerate a person's Organizations, fleet, files, or Agents across Organizations, and never expose a Machine's bindings or Agents in one Workspace to callers outside that Workspace. A credential or Group in one Workspace grants nothing in another, and an Organization role grants no Workspace data access without Workspace membership.
- An artifact link, instruction, notification route, or wakeup grants no resource access. Filter HTTP responses, history, automation inputs, and event payloads under current authority; invalidation WS frames carry only scope and sequence hints.
- Delegated alerts contain only fields that the configured destination may receive. Runtime tool secrets, chat credentials, transcripts, and local Working Memory stay outside OwlSpace.

Next: [Kanban state machine and handoffs](04-kanban-state-machine-and-handoffs.md).
