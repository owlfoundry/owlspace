# 03. Identity, permissions, and privacy

## Human identity

Every human user has one internal immutable `account_id` in `accounts` (with optional normalized, non-unique email, display name, and `active | disabled` status). Deployments compose authentication explicitly through configuration flags—`OWLSPACE_AUTH_LOCAL_PASSWORD_ENABLED`, `OWLSPACE_AUTH_OWLAUTH_ENABLED`, and `OWLSPACE_AUTH_LOCAL_SIGNUP_ENABLED` (default `false`)—so standalone self-host deployments (single-organization mode) can run with built-in email-and-password authentication alone or alongside OwlAuth, while multi-organization B2B wrappers disable `local_password` and authenticate exclusively through external identity (`owlauth`). Startup rejects configurations with no enabled provider or with `OWLSPACE_AUTH_LOCAL_PASSWORD_ENABLED=true` under `TenancyMode::MultiOrganization` (preventing cross-Organization account-reset or disablement ambiguity).

### Composable authentication providers

- **Built-in email & password (`local_password`, `local_credentials`, single-organization deployments only):**
  - Stores a unique normalized email as the login username in `local_credentials` and salted Argon2id password hashes alongside `password_version` and `must_change_password`. Rate-limit login, registration, invite redemption, and password-reset endpoints.
  - **First-boot administrator bootstrap:** Only while `accounts` is empty and `local_password` is enabled, startup creates the initial administrator as `owner` of the deployment's single fixed Organization and `admin` of its `default` Workspace from `OWLSPACE_BOOTSTRAP_ADMIN_EMAIL` and `OWLSPACE_BOOTSTRAP_ADMIN_PASSWORD` (or `..._PASSWORD_FILE`). If those variables are absent on an empty database, the SPA at `{base_path}/setup` uses the one-time `/api/browser/setup` bootstrap API. The API serializes initialization under an advisory lock and returns `404` once the first account exists; environment bootstrap then does nothing.
  - **Controlled onboarding:** Public open registration (`OWLSPACE_AUTH_LOCAL_SIGNUP_ENABLED`) is disabled by default. In the single fixed Organization, an `owner` (or `admin` via invites) onboards members either by creating an account directly (setting a one-time initial password with `must_change_password = true`) or by minting a role- and seat-bounded invite link where new users register with email and password atomically during redemption.
  - **Zero-SMTP password recovery:** Because `local_password` runs exclusively in single-organization deployments, an Organization `owner` can issue a single-use, short-lived password reset link (`{base_path}/reset-password/{token}`, stored hashed in `password_reset_tokens` and revealed once) or disable an account without cross-Organization takeover risk. Completing a reset advances `password_version`, revokes all active BFF sessions for that account, and clears `must_change_password`.
- **OwlAuth OAuth/OIDC (`owlauth`, `identity_bindings`):**
  - Bind a human account by `(owlauth_project_public_id, owlauth_sub)`. Pin the configured Project and `app_id`. Email and projection fields are attributes, not identity keys or permission sources. A newer provider projection can update the stored email and display name. OwlSpace never auto-merges accounts by email.
  - The same-origin BFF completes the OwlAuth Runtime handoff with state, PKCE, and an exact callback URI. Verify issuer, signature against the Project JWKS, audience, expiry, and `app_id`. Store provider tokens encrypted on the server and fence refresh rotation. Keep them out of browser code.
  - Verify raw-body HMAC-SHA256 webhooks (`/api/webhooks/owlauth`) using `{timestamp}.{event_id}.{raw_body}`, enforce the replay window, pin the Project and Application, deduplicate event IDs, and apply `user.projection.created`, `user.projection.updated`, and `user.projection.disabled` monotonically per subject. Acknowledge only after durable acceptance. Rehydrate known gaps on demand.
  - OwlAuth-only, single-Organization OSS deployments create an unprivileged account and identity binding at first login. An operator runs `owlspace-server admin grant-owner` with exactly one selector: `--email <email>`, `--account-id <id>`, or `--sub <sub_id>`. The command grants the first or an additional owner, or restores owner access during operator recovery. A subject selector is scoped to the configured OwlAuth Project. An email selector must resolve to exactly one account; otherwise use `--account-id` or `--sub`.
  - In multi-Organization deployments, first login creates the account, identity binding, team Organization, default Workspace, and session atomically. The human is the Organization owner and initial Workspace admin. Existing bound accounts keep their memberships at subsequent logins.
  - Handle upstream identity merges manually if needed. Preserve historical audit attribution and require explicit resolution of memberships, credentials, and Organization ownership.
- **Hybrid identity boundary:** Linking a local password identity to an OwlAuth identity requires explicit authorization from the existing account and proof of the OwlAuth identity. A matching email is not proof of control. In a single Organization, the operator can run `grant-owner` to recover an OwlAuth-bound owner disabled by upstream projection after verifying the restored upstream identity. A local administrator disable remains in force, including after newer upstream projections.

### Shared BFF sessions and lifecycle

- All authentication modes share the same opaque revocable `__Host-` session cookie and live local account and scope checks. The [sign-in binding cookie](09-http-ws-cli-and-mcp-contracts.md#browser-session-and-administration) keeps delayed renewal responses from changing the signed-in browser's identity. Browser mutations and Browser WS admission require exact `Origin`. Authenticated Browser mutations also require session-bound CSRF proof.
- Local password sessions have a fixed seven-day lifetime by default. With `OWLSPACE_AUTH_LOCAL_SESSION_RENEWAL_ENABLED`, authenticated foreground activity can reset an eligible session's deadline to 168 hours after renewal. An expired or revoked session cannot renew. Turning the option off stops further renewal and keeps deadlines already committed.
- An OwlAuth session expires at the earlier of the provider's Application session expiry and the local 168-hour window. An explicit foreground activity renewal can advance both deadlines only when the OwlAuth Application opts in and Runtime grants the session idle-renewal capability. Ordinary provider refresh rotates tokens without advancing the BFF deadline. Missing capability keeps the session fixed, including with older Runtime versions.
- BFF-only actions require a live human session and the applicable current role and resource ownership. Core rechecks session and authorization under the write fence. Scoped PATs, MCP OAuth grants, and Agent Credentials cannot exercise BFF-only authority, including tenant administration, credential issuance, OAuth consent, and Machine enrollment.
- For OwlAuth sessions, Core refreshes expired access tokens and checks the configured Project, Application, subject, and session through Server API introspection before Organization membership changes, Workspace deletion, credential issuance, OAuth consent approval, and sensitive cloud fleet writes. Explicit logout revokes the local session and attempts to revoke the provider's Application session.
- Local password changes verify `current_password`. Changing or resetting the password advances the credential version and revokes prior local sessions.
- Disabling an account (by the single-organization `owner` in `local_password` mode or via OwlAuth `user.projection.disabled`) suspends local human admission, revokes BFF sessions, Scoped PATs, pending PAT exchange codes, and MCP OAuth grants, and suspends credentials owned by the affected Member under local policy. Commit authority changes before scheduling WS kicks. Local account disablement preserves an active Organization owner. If upstream disablement leaves no active owner, restore access through explicit operator recovery.

Machine, Agent, PAT, and MCP OAuth authorization uses OwlSpace's local database and credential state. External identity provider outages leave established Machine work running.

## Organization administration and invites

An Organization holds `owner`, `admin`, `member`, and `viewer` roles for human accounts. Fixed and team Organizations support multiple owners. An existing owner can promote an existing Organization member to owner, or demote or remove an owner. Ownership changes retain at least one active owner.

Organization owners and admins rename the Organization and manage Workspace creation, archiving, reopening, deletion, and Organization-wide usage. Only multi-Organization deployments accept additional Organization creation. The default Workspace remains active; only archived Workspaces can reopen, and deletion is irreversible. Only owners can assign or change the Organization `admin` role; admins manage `member` and `viewer` roles. Removing a human from an Organization removes their active Workspace memberships and Group assignments there. Creating an Organization creates its `default` Workspace with `default_access = 'write'` and assigns its creator a local Workspace `admin` role.

### Zero-seat read-only `viewer` role

`viewer` is a zero-seat role at both the Organization (`organization_members.role = 'viewer'`) and Workspace (`members.role = 'viewer'`) layers:

- **Zero seats, unlimited count:** Billable Organization seat checks (`QuotaPolicy`) count only active `organization_members` with `role IN ('owner', 'admin', 'member')`. Organization `viewer` memberships consume zero seats and have no seat cap.
- **Role ceiling across layers:** An Organization `viewer` may only hold Workspace role `viewer` within that Organization and cannot enroll or own Organization Machines or register Agents. A direct Workspace `member` or `admin` assignment or a billable Workspace invite upgrades an Organization `viewer` to Organization `member` atomically under the seat limit. Demoting a billable role to Organization `viewer` atomically demotes their Workspace memberships to `viewer` and fences write-scoped credentials and Machine ownership.
- **Workspace read ceiling:** An Organization `viewer`, or a Workspace `viewer` without Organization administrative authority, can read authorized resources and receive Browser invalidations. The narrow personal-state exception allows the viewer to manage their own Channel read cursor, Inbox read and Done state, notification preferences and subscriptions, and [Card follow state](04-kanban-state-machine-and-handoffs.md#card-following) with `CardRead`. Authenticated Browser sessions also have the text-only discussion exception below. No fleet grant or delegated credential scope gives a `viewer` resource writes, Machine dispatch authority, or administrative access. Card creation, comments, and gate resolution remain outside the exception.

### Role- and seat-bounded invite links

Authorized administrators mint revocable invite links (`invites`, stored as hashed high-entropy tokens revealed once on creation) scoped either to an Organization or to a specific Workspace:

- Each link specifies its target scope, granted role (`viewer`, `member`, or `admin`; never `owner`), `max_uses` (enforced atomically via `uses_count < max_uses` when set), and `expires_at`.
- Links granting `member` or `admin` require a positive `max_uses` and a future `expires_at`. Links granting `viewer` may set `max_uses = NULL` (unlimited uses) and `expires_at = NULL` (valid until explicitly revoked) to support open read-only onboarding for signed-in visitors.
- Only an Organization owner can mint an Organization `admin` invite. Workspace admins and Organization owners/admins can mint Workspace invites. Workspace invites grant Organization `viewer` or `member` as needed, preserving higher roles. An invite above the existing role promotes the caller in the invite's scope.
- An administrator lists unrevoked, unexhausted, unexpired invites in the exact Organization or Workspace scope. Invite previews reveal only the Organization name, optional Workspace name, role, and enabled auth providers. Preview does not redeem the invite and reports unknown or unavailable links uniformly.
- Redeeming `{base_path}/invite/{token}` enforces `QuotaPolicy` deduplicated Organization seat limits atomically at join time for billable roles (`member`, `admin`; minting links never reserves seats, and `viewer` redemptions consume zero seats). An already-signed-in user accepts directly (idempotent without burning a use if already a member at equal or higher role); an unauthenticated visitor can sign in via an enabled provider or, when `local_password` is enabled, register with email and password and redeem the invite in one atomic transaction.

## Two permission planes and RBAC evaluator

All authorization checks run through one central `Authorizer` inside the active PostgreSQL transaction handle across three explicit action families—`OrgAction` (Organization administration, invites, Workspace lifecycle, Machine enrollment, billing), `WorkspaceAction` (`*Read`, `BoardWrite`, `CardWrite`, `CardComment`, `CardClaim`, `FileWrite`, `AutomationWrite`, `WorkspaceManage*`), and `DispatchAction(machine_id, agent_id)`—in fixed precedence order:

1. **Admission:** Verify active account, active Organization membership, any applicable local principal, and current `credential_version` / `password_version` / session revocation state.
2. **Non-overridable ceilings:** Enforce the `viewer` Workspace read ceiling, `agent` prohibition on BFF-only account, tenant-administration, and credential-issuance actions, Scoped PAT and MCP OAuth scope intersection and prohibition on BFF-only actions.
3. **Plane and grant resolution:** Evaluate Organization role, Workspace `default_access` and explicit Workspace roles for data, and `group_machines` for fleet dispatch, and intersect Agent permissions with the owning human Member's current effective permissions.

**Inbound dispatch.** Each Workspace has a built-in `default` Group. New Members, Agents, and attached Machines enter it. A scheduler principal can target a Machine attached to that Workspace only when it has dispatch authority (never `viewer`) and belongs to a Group with a scheduling grant to that Machine. Group membership is not itself a grant: with `default_access = write` the default Group receives the default scheduling grants; with `read` or `none` an administrator configures scheduling grants explicitly. Custom Groups isolate fleets by removing overlapping default grants or memberships. The grant applies to that Machine within the Workspace, including every Agent registered on it for that Workspace. Select a registered Agent explicitly or resolve the Machine's Workspace `default_agent_id`; confirm the target and source authority at dispatch and claim. Machine scheduling instructions are readable only within the caller's authorized fleet view. At each [scheduled or event firing](05-event-bus-wakeup-and-loop-guard.md#automation-runs-and-failures), recheck the recorded authorizer's current scope and dispatch grant to the target Machine and the target Agent's current grants. `local_daemon` and `managed_service` use the same checks.

### Workspace access

An Organization owner or admin has full human read, write, and management authority throughout their Organization, including private Workspaces, without local membership. A local Workspace admin has the same authority in that Workspace within their Organization ceilings. Archived Workspaces allow reads and management including invite revocation, and reject data writes and invite minting. Deleted Workspaces deny access. Organization administrators can govern Workspaces without a local Workspace admin.

| `default_access`  | Baseline for active Organization members                                                                      |
| ----------------- | ------------------------------------------------------------------------------------------------------------- |
| `write` (default) | Read and write; Organization viewers can only read.                                                           |
| `read`            | Read; writes require an explicit Workspace `member`/`admin` role.                                             |
| `none`            | Private; discoverable and accessible to ordinary members and viewers only with explicit Workspace membership. |

For other humans, take the maximum of baseline and explicit Workspace membership (`viewer` = read, `member` = write), then apply the viewer ceiling. Discovery requires read access. A non-admin membership does not provide management authority. Groups isolate fleets and confer no data authority. Administrators can rename or delete custom Groups. Deletion removes their principal and Machine grants atomically and rechecks dispatches that depended on them. The built-in `default` Group keeps its name and cannot be deleted.

A `member`-kind principal (human Member) and an `agent`-kind principal (Agent) use scoped grants with distinct IDs and audit attribution. Owners can narrow or configure their Agents within the Workspace ceiling. Dispatching an Agent grants neither the caller nor Agent additional data access. Account management, tenant administration, and credential issuance operations that require the BFF cannot be delegated to an Agent, Scoped PAT, or MCP OAuth grant. On Kanban Cards, authorized humans and Agents collaborate under the same Workspace RBAC and Card `revision` fence. Opening and resolving a [Blocking Gate](04-kanban-state-machine-and-handoffs.md#notifications-and-blocking-gates) use standard `CardWrite`.

| Credential                           | Admission boundary                                                                                                                                                                                                                                   |
| ------------------------------------ | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Machine Credential                   | One Organization Machine across its explicitly bound Workspaces; WS and Machine-only operations, with [Owner Personal Skill reads for local sync](09-http-ws-cli-and-mcp-contracts.md#http-skill-api). Machine Credentials cannot access Connectors. |
| Agent Credential                     | One Workspace Agent principal under an attached parent Machine and current Workspace/owner ceilings; CLI or MCP access                                                                                                                               |
| Scoped personal access token (`PAT`) | [Delegated human authority](#scoped-pats-and-exchange-codes) within one Organization, selected Workspaces, scopes, and API surface                                                                                                                   |
| PAT exchange code                    | Single redemption within 10 minutes for a [pre-authorized Scoped PAT](#scoped-pats-and-exchange-codes)                                                                                                                                               |
| MCP OAuth access token               | [Delegated human authority](#mcp-oauth-delegation) for the Remote MCP resource only                                                                                                                                                                  |
| Enrollment token                     | Single redemption within 10 minutes for the issuing human's Organization (plus optional initial Workspace bindings) and Machine kind                                                                                                                 |

Store high-entropy Machine and Agent credentials as hashed verifiers with lookup identifiers. An authorized human issues a one-time [Machine enrollment code or directly registers an Agent](09-http-ws-cli-and-mcp-contracts.md#machine-enrollment-and-agent-registration) through the BFF. Both credentials are long-lived. Check account and membership status, scope, revocation, and the current credential fence for each use. Keep Machine transport authority separate from Agent data authority.

Explicit revocation advances `credential_version`, fences old operations, and enqueues kicks for affected WS carriers. Detaching a Workspace removes dispatch authority and durably kicks its carrier. Local harnesses use the OS user's permissions; Core enforces RBAC and credential scope. Keep credentials out of URLs, logs, browser storage, and events.

### Cloud managed service credentials

A [BYO cloud connection](07-daemon-and-agent-integrations.md#byo-cloud-managed-agent-services) owns one Organization `managed_service` Machine and can attach it to multiple Workspaces. Use standard `Group -> Machine` dispatch grants for each attachment. Organization owners or admins manage the connection. The Machine owner needs current Workspace write access to register, bind, or rebind a BYO Agent on that Machine. The carrierless Machine has no Machine WS credential.

The [dedicated Browser registration route](09-http-ws-cli-and-mcp-contracts.md#cloud-managed-agent-apis) creates an unbound Workspace Agent and reveals its standard, revocable `owls_agent_...` credential once so the Machine owner can configure OwlSpace Remote MCP on the provider. Binding and rebinding retain the current credential; neither operation issues or restores a credential. Current Workspace grants and the Agent owner's ceiling govern tool calls. Disconnecting the connection revokes all its Agent Credentials; unbinding revokes the affected Agent Credential and fences its deliveries.

Encrypt provider API keys and webhook signing secrets at rest with scoped AEAD bound to the Organization, Machine, provider, and secret purpose. Keep the deployment master key outside PostgreSQL. Re-enter the provider key when `base_url` or the provider origin changes; never forward a stored key to the new origin. Keep both outbound provider secrets and inbound Agent Credentials out of logs, catalog data, and Browser storage.

### Channel and DM authority

Channels reuse `WorkspaceAction` and `DispatchAction`. Channel roles narrow participation within Workspace authority; they cannot bypass a Workspace grant, a `viewer` ceiling, or an Agent's owner ceiling.

- **Public:** Any principal with Workspace read access can discover and read.
- **Private:** A caller needs current Workspace read authority and explicit Channel membership. Workspace admins and Organization owners or admins can discover, read, and manage public and private Channels without joining.
- **Agent DM:** Only the bound human account above the `viewer` ceiling and the bound Agent can read, each under current Workspace read authority. Administrator roles and Machine ownership grant no DM access. DM exchange requires the human's active Workspace write authority and `DispatchAction` to a live, attached target with read authority. An Agent send also requires the Agent's own write authority. The authenticated Agent can start a DM by addressing a rostered human directly. First contact requires the same exchange authority as a reply and no prior conversation or approval. The Agent credential fixes the sender; a delegated Human cannot use it to act as an Agent. The human can reset context while exchange is enabled. Loss of governing authority leaves retained history under current read rules.
- **Human DM:** Only the two participant accounts can read, with current Workspace read authority. Administrator roles grant no access to other pairs. Browser sessions and delegated Humans can open and access their own pairs; Agent credentials cannot discover or access any Human DM. Open and exchange require an active Workspace and both accounts to be active, active in the Organization, and rostered in the Workspace (an active local Workspace member or active Organization owner/admin). Baseline Workspace access alone does not grant exchange. Loss of roster eligibility disables exchange and leaves retained history subject to current read authority.

Workspace administrators set public and private Channel creation policies independently to `members_and_admins` (default) or `admins_only`. Eligible human Workspace writers can create under `members_and_admins`; `admins_only` requires Workspace management authority. A `viewer` cannot create Channels or open an Agent DM. The human creator is a `manager`.

Explicit `channel_members` roles are `manager` and `member`. A manager changes settings, topic, instructions, project, Loop Guard overrides, and `posting_policy`; manages human and Agent membership; archives the Channel; and can convert an eligible public Channel to private. Workspace admins and Organization owners or admins have manager authority on both kinds. A member can read, post under the current policy and Workspace authority, or leave. Public and private Channels evaluate their posting policy after the current visibility and role checks:

- `all_members` (default) allows Workspace writers and the Browser viewer exception.
- `writers_only` requires Workspace write authority.
- `managers_only` requires Workspace write authority and Channel management authority. A stale Channel manager role does not override the Workspace viewer ceiling.

A Channel manager can select one default response Agent with current dispatch authority. The Agent needs attention capability, read and write grants, and permission to post under the Channel policy. Selection adds a missing private Channel membership as `member`; it cannot confer manager status. Removing the Agent from the Channel, or demoting it under `managers_only`, clears the selection. Changing or clearing the selection leaves other memberships intact. Missing dispatch or response authority suppresses automatic delivery without blocking an otherwise authorized post.

Transport presence is advisory; it grants neither [Agent owner authority](#workspace-access) nor a dispatch credential. The [Fleet projection](09-http-ws-cli-and-mcp-contracts.md#board-agent-and-card-execution-status) reports credential and owner-write eligibility separately.

A Browser `viewer` with Workspace read authority can post text with human mentions and visible Card references in readable `all_members` Channels and eligible Human DMs. The same exception allows editing or soft-deleting their own messages, including deleting a message with pre-existing files. Edits preserve existing attachments; the exception grants no attachment writes or Agent mentions. Workspace and Channel policy checks precede write-suspension admission for these writes. Delegated Human and Agent credentials cannot use the exception.

Human DMs support no settings or membership changes, thread reset, Loop Guard, or Agent mentions. Eligible Workspace writers can still attach Chat Files and create a Card from a readable Human DM message under the usual Card rules.

An explicit Agent mention requires the actor's `DispatchAction(machine_id, agent_id)` and the target Agent's live read authority. For a private Channel, an authorized manager with that dispatch grant must explicitly add the Agent before it can read, download attachments, or be woken. Agents cannot self-join private Channels. Apply these checks equally to local and managed Agents, at admission and on subsequent use. On conversion to private, only explicit members and administrators retain access; recheck pending wakeups under the new policy.

Apply current Channel authority to discovery, history, unread state, Card link projections, notifications, and Chat Files. A caller without authority receives no private Channel or DM identifiers or content.

### Personal Context authority

Instructions, Memory, and Skills are scoped to an Organization, a Workspace, or a Personal namespace. Organization context is readable by active Organization members and by Agents with live Workspace `Read` in that Organization. Organization context writes require an Organization Admin or Owner, and the Organization must permit writes. Agents cannot mutate Organization Instructions or Memory. Workspace context uses ordinary Workspace read and write authority.

Personal context belongs to `(organization_id, account_id)` and spans the account’s Workspaces in that Organization. Humans read their own namespace as active members and write it with at least the Organization `member` role and live write access. Scoped PATs and MCP OAuth also remain subject to their Workspace and action ceilings.

An Agent receives its owner's Personal Context according to the actual delivery source:

| Delivery source                                                        | Personal Instructions and Skills | Personal Memory |
| ---------------------------------------------------------------------- | -------------------------------- | --------------- |
| Agent DM with its owner as the human participant                       | Yes                              | Yes             |
| Scheduled automation authorized by the owner                           | Yes                              | Yes             |
| Card work or explicit Card or Channel mention triggered by the owner   | Yes                              | No              |
| Other deliveries, including ambient attention and event-triggered runs | No                               | No              |

The table governs reads and delivery projection. An Agent needs an owner DM or owner-authorized Schedule to mutate Personal Instructions or Memory. Claim-scoped tools also require the ordinary Workspace action: `Read` for reads, `Write` for mutations, and both for literal edits. Conflict and matching errors include current content only when the caller has current read authority for that namespace.

Core resolves a recorded human account directly or through its Workspace Member principal. An Agent principal does not resolve to its owner for this rule. Schedule eligibility uses the authorizer recorded on the delivery. Remote MCP and Machine HTTP recheck the current Agent credential, grants, and owner ceiling and validate a live claim for that Agent in the same transaction as the delivery-scoped read. Agent native MCP Skill discovery and resource reads have no delivery selector and expose Organization and Workspace Skills to Agents. A Machine Credential on the Skill read API requires a live binding to that Workspace and its owner’s current Workspace `Read` authority; it reads Organization Skills, Workspace Skills, and that owner’s Personal Skills. See [Instructions and Memory](09-http-ws-cli-and-mcp-contracts.md#instructions-and-memory) and the [Skill package API](09-http-ws-cli-and-mcp-contracts.md#skill-packages).

### Connector authority

Each [Connector](09-http-ws-cli-and-mcp-contracts.md#connectors) belongs to one Organization, Workspace, or Personal namespace. Browser management uses the same namespace authority as Skill packages: Organization Admin or Owner, Workspace `Write`, or the active Personal owner with Organization role `member` or above.

Organization members can read Composio key status and browse the Organization's upstream toolkit directory. Only Organization Admins and Owners can set, rotate, or remove the key. Composio authorization uses the Connector's namespace write authority and an opaque Connector identity independent of the initiating human account.

Connector proxy tools require current Workspace `Write`. Human Scoped PAT and MCP OAuth callers see their Organization and Workspace Connectors and their own Personal Connectors within the delegated grant. Agents also see Organization and Workspace Connectors. An Agent can see or use an Owner Personal Connector only with the `delivery_id` of its live claim and a source eligible for Personal Instructions and Skills in the table above. Other actors’ deliveries, Ambient attention, and Event Triggers grant no Personal Connector access. Machine Credentials have no Connector authority.

Core authorizes access to the Connector. Its upstream credential determines upstream access; the Connector has no separate per-tool ACL.

### Runtime account authority

A browser human with the existing Fleet read authority for a specific Agent may read its effective runtime account usage while `share_runtime_usage` is enabled. The switch defaults on; the Agent owner and Machine owner can still read with it off. Dispatch is independent. The summary carries no account ID, name, email, or external identifier and grants no Machine account directory access. Another Agent linked to the same pool can still share it.

Only the Machine owner can read the Machine account directory, Agent account policy, and last verified slot ID. Changing sharing or account policy requires the Machine owner and current Browser write authority in the Agent’s attached Workspace. Web sign-in requires the same authority in an attached Workspace. Local registration and unregistration use the enrolled Machine Credential; they do not change any Agent grant. An administrator acting for someone else does not inherit this authority. The Machine Credential can publish only on its own current live bindings. See [runtime accounts and usage](07-daemon-and-agent-integrations.md#runtime-accounts-and-usage).

### Local Machine project authority

The Machine publishes its current list of local directories found by the daemon or added by the Owner. Return directory names and paths under the current Workspace and fleet read authority for that attached Machine. Workspace, Board, Card, and Channel configuration follows the owning resource's write authority and explicit per-Machine mappings require dispatch authority. Paths establish routing only; both permission planes remain in force. See [project directory reporting and mapping](09-http-ws-cli-and-mcp-contracts.md#local-project-directory-reporting-and-mapping).

## Scoped PATs and exchange codes

A Scoped PAT binds one human account to one Organization, explicitly selected Workspaces within it, explicit read/write scopes, an optional expiry (`expires_at`), and a `surface` of `mcp_only` or `all`. Core checks live account status, Organization and Workspace memberships, and role and policy ceilings at issuance and on each call. `viewer` cannot delegate write scopes. A PAT's recorded grants only narrow current Member authority. The Organization binding limits tenancy; a Scoped PAT cannot authorize an Organization-level action without a Workspace scope, including an Organization-wide usage rollup. PATs cannot authorize BFF-only actions.

`mcp_only` is the default for fixed MCP API keys and MCP setup codes. It authorizes only `POST /api/mcp` and is rejected on every other surface, including `/api/machine/*`. `all` admits the PAT on both surfaces, subject to each operation's credential and authorization rules. Use distinct non-secret lookup prefixes for the two PAT surfaces so operators and secret scanners can distinguish them. Store only hashed verifiers and lookup identifiers; reveal the plaintext secret once in a `Cache-Control: no-store` response.

Direct PAT issuance and creation of a one-time exchange code require a BFF session, exact `Origin`, and CSRF proof. Reveal the code once in a `Cache-Control: no-store` response. It binds the pre-authorized account, Organization, selected Workspaces, scopes, surface, and optional PAT expiry. The code itself authenticates redemption. Recheck the live account, memberships, role ceilings, and Workspace policy against the approved parameters. Consume the code and mint the PAT atomically; the caller cannot broaden or replace the pre-authorized parameters. An expired, cancelled, or consumed code cannot authorize redemption.

Revoking a Scoped PAT or MCP OAuth grant immediately bars further calls made with it. Durable schedules and event triggers remain governed by the [recorded authorizing principal's current grants](05-event-bus-wakeup-and-loop-guard.md#automation-runs-and-failures).

## MCP OAuth delegation

The [OAuth facade](09-http-ws-cli-and-mcp-contracts.md#oauth-21-for-remote-mcp) uses the shared BFF session and the same consent flow with each enabled provider (`local_password` or `owlauth`) in both tenancy modes. Provider availability follows [human identity configuration](#human-identity). Consent writes use exact Origin and session-bound CSRF proof. The browser session authenticates consent; Core issues its own MCP credentials.

A grant binds one account and OAuth client to one Organization and the selected Workspaces and read/write scopes. The human selects an Organization explicitly in `multi_organization`; `single_organization` uses the deployment's fixed Organization. Offer only the caller's active memberships and authorized Workspaces and scopes. Recheck each selected Workspace, its policy, and the role ceiling before approving or issuing a credential. `viewer` cannot delegate write scopes, and access to any other Organization or unselected Workspace requires separate authorization. Archived Workspaces remain eligible for read scopes; write scopes require active Workspaces. Deleted Workspaces are ineligible.

OAuth authorization uses the same Authorizer ceilings, scope intersection, live account and membership checks, revocation, and BFF-only exclusions as Scoped PATs. Core issues short-lived opaque access tokens and rotates opaque refresh tokens in a grant family for clients registered to use the refresh grant. Each refresh rechecks current authority and can issue only scopes within consent and current grants. Reuse of a rotated refresh token revokes the entire family, including its access tokens. The human can inspect and revoke OAuth grants alongside Scoped PATs in [PWA credential settings](10-pwa-ui-operations-and-tech-stack.md#embedded-installable-pwa).

## Collaboration identity and personal state

`whoami` evaluates the bearer and current authority together. An Agent receives its live registration, owner, Machine, Workspace, and effective capabilities. A Human receives the Organization role and the intersection of the credential grant and live Authorizer admissions. Archived Workspaces remain readable when admitted; suspended Organizations retain authorized reads and deny work writes. Deleted or inaccessible Workspaces are omitted. The identity and collaboration directory projections contain no credentials, email addresses, Machine paths, or Group topology.

Workspace Read admits the collaboration directory. `can_dispatch` applies the current Machine dispatch grants, target owner ceiling, and credential eligibility. Presence uses current carriers or managed runtime observations as advisory context, separate from dispatch authorization.

The human Inbox, Channel read cursor, and Card follow state use current Workspace Read under Browser or delegated Human authority. Agent credentials cannot act on behalf of their owner in these paths.

## Automation authority

Creating, modifying, or enabling a schedule or event trigger requires `AutomationWrite` and the applicable resource and dispatch grants for every configured target Agent, evaluated under the caller's normal Workspace and owner authority ceilings. Authorized Agents exercise `AutomationWrite` directly under those same checks without a separate human approval gate.

[Automation admission](05-event-bus-wakeup-and-loop-guard.md#schedules-and-event-triggers) records an immutable audit and change-log entry for every mutation and enforces configured quota caps and [Loop Guard](05-event-bus-wakeup-and-loop-guard.md#loop-guard).

## Privacy invariants

- Never enumerate a person's Organizations, fleet, files, or Agents across Organizations, and never expose a Machine's bindings or Agents in one Workspace to callers outside that Workspace. A credential or Group in one Workspace grants nothing in another. Derive each Workspace response from current Workspace access, including Organization administrator authority and `default_access`.
- An artifact link, instruction, or wakeup grants no resource access. Filter HTTP responses, history, Inbox notices, automation inputs, and event payloads under current authority; Browser WS carries only [scoped invalidation hints](09-http-ws-cli-and-mcp-contracts.md#browser-invalidation-hints).
- Outbound webhook payloads contain only allowlisted fields. Runtime tool secrets, chat credentials, and transcripts stay outside OwlSpace.

Next: [Kanban state machine and handoffs](04-kanban-state-machine-and-handoffs.md).
