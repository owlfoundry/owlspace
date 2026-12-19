# Profiles and daemon

One default daemon per OS account serves all configured Organizations. The managed service and starts using the OS account's default state root share the account lock and also take their state root's `run/daemon.lock`. An explicitly selected independent, unmanaged state root takes only its own `run/daemon.lock`. A profile connects one deployment and Organization to a local Machine and keeps its own credentials, bindings, and delivery ledger. The daemon discovers harnesses and [local projects](project-workspaces.md) at startup and reload. IPC, carrier setup, and saved terminal reports proceed during the first harness probe. Native claims and receipt execution wait for that probe to establish runtime availability. Workspace attachment and project mapping changes reach the service through binding sync.

| Scope   | What it owns                                                                                                            |
| ------- | ----------------------------------------------------------------------------------------------------------------------- |
| Daemon  | User service, private local IPC, and shared runtime capacity                                                            |
| Profile | Canonical origin, immutable Organization ID, unique local alias, `machine_id`, Machine credential, bindings, and ledger |
| Agent   | Own credential scoped to the profile, Workspace, and Agent registration                                                 |

Machine credentials and state do not cross profiles. A bad profile or unavailable credential store does not block the others.

## Enrollment and repair

`owlspace enroll <origin> --token <code>` uses `default` when available, then derives a portable alias from the canonical origin host. Collisions get `-2`, `-3`, and so on. An explicit `--profile` keeps the named alias and fails if it is already enrolled. The Machine display name defaults to the cleaned OS hostname, falling back to the alias; `--machine-name` overrides it.

Supply the one-time code as an argument, via `--token-stdin`, or at the hidden prompt. An automatic enrollment checks pending journals before contacting Core. A pending attempt for the same origin or an attempted code under any alias requires recovery. Enrollment reserves its journal before redeeming the code. `--recover-enrollment` accepts a replacement code via the same inputs; local journal recovery and discard take no code. Recovery and discard use the explicit profile or `default`; use the reported alias for any other pending profile.

1. Inspect the [one-time Machine enrollment code](../09-http-ws-cli-and-mcp-contracts.md#machine-enrollment-and-agent-registration) without consuming it. Verify the Organization, available profile alias, and credential-store writability. Generate and retain the intended Machine ID.
2. Redeem using that Organization and Machine ID. Store the issued long-lived credential and profile, then reload the daemon. If reload fails, report that activation remains pending.
3. If redemption may have succeeded but the credential is missing, inspect the Machine registration by its ID. Revoke a committed unusable registration or credential and request a fresh code. If the credential reached the store, finish saving the profile instead of redeeming again.

In the PWA register an Agent under one attached Workspace, then provision its issued credential locally for that Agent. Use a separate profile for another Organization and reuse the same profile when attaching another Workspace in the same Organization. Revocation stops affected admission. An alias change does not change a registration or credential.

## Daemon and local control

Use a per-user supervisor or run `owlspace daemon` in the foreground. The launchd LaunchAgent starts at macOS login and restarts on failure with a five-second throttle. The systemd user unit starts with the user manager and restarts failures after five seconds. On Linux without a login session, enable lingering with `loginctl enable-linger "$USER"`; `daemon install` and `doctor` suggest it when logind reports it disabled. The Windows task starts at user logon and retries failures up to three times at one-minute intervals.

A graceful daemon exit does not trigger a restart. Manual stop cancels pending retries. macOS unloads the LaunchAgent but keeps its plist; Windows disables the task until an explicit start, restart, or installation enables it. An unconfigured daemon stays idle without outbound connections, including update checks. Startup and upgrade use the same lock scope: default starts, managed services, and explicit paths to the account's default or registered service root use the account lock; independent `OWLSPACE_HOME` roots use only their own state lock. Give the service the same configuration and credential references as the foreground process; if a platform credential store is unavailable for a service, report that condition and offer foreground operation or explicitly configured access-restricted storage.

Use a Unix socket with mode `0600` on macOS/Linux or a named pipe with a user-only Windows ACL; open no network listener for service control. Negotiate IPC compatibility before control requests; reject unknown versions without applying mutations. Do not put bearer credentials, Card payloads, or transcripts in the control protocol. `start` confirms ready IPC; `stop` and `restart` follow [drain](installation-and-upgrades.md#drain-and-service-control). `reload` validates each changed profile before replacing its configuration, preserves unaffected carriers, and returns per-profile outcomes. Report failed reloads and which configuration remains active. The shell running the command is not the service's configuration authority.

By default, a profile can run eight invocations at once, including up to four on a single runtime, and hold up to 16 outstanding receipts. The daemon shares 16 invocation slots across profiles.

On Windows, private local state belongs to the current user or uses the elevated token's built-in Administrators default owner. Access rules grant rights only to the current user or SYSTEM, and private directories protect their inheritable rules. A stalled permission check fails after 10 seconds of helper I/O; the next check starts a fresh helper.

The CLI client reads up to 16 MiB per JSON control-plane response. File payloads use a separate streaming path.

### Runtime account management

Enable the local profile that owns the Machine with `owlspace daemon runtime-accounts --profile <alias> enable`. Run the same command with `disable` to withdraw permission. Profiles start disabled. The daemon watches this local setting, stops remote sign-in when disabled, and removes the profile’s account observations from Core. Disabling account management keeps locally enrolled credentials and blocks new work that requires an isolated slot while the selection cannot be verified. The daemon records renamed homes as unconfirmed until Core returns a durable decision, and resubmits their IDs after a lost response or restart. Rejected homes stop counting toward the slot limit and are no longer inspected or used. Their native credentials stay on disk.

Use `owlspace daemon runtime-accounts --profile <alias> label --slot <id-or-suffix> --name <label>` to name a verified isolated slot. The full slot ID or its unique last eight characters identifies the slot. Use a short, recognizable label without an email address. Machine owners see the labels; shared Agent usage omits them. See [provider support](harness-playbooks.md#runtime-account-support) and [account selection and privacy](../07-daemon-and-agent-integrations.md#runtime-accounts-and-usage).

## Binding reconciliation

Fetch the versioned Machine binding snapshot at startup, reload, reconnect, and after the first carrier becomes routable. The post-open read closes the gap before invalidations can arrive. Keep one outbound carrier per attached Workspace. Each daemon process uses a fresh `generation`; Core advances `connection_epoch` on admission. Discard older snapshots, apply current bindings and project mappings together, close removed carriers, and stop their admission. Publish the bounded project directory list when it changes; never send history contents.

On [versioned invalidation](../09-http-ws-cli-and-mcp-contracts.md#shared-gatewaycore-contract), use a single coalescing refresh per profile. Acknowledge a version only after reconciling a snapshot at least that new. Retry unapplied snapshots with bounded backoff, and repeat an already applied acknowledgment when the current carrier redelivers it. An idle connected profile does not poll Core; when a valid profile has zero current bindings and no carrier, discover the first binding with backoff. A revoked credential stops retries until repaired. Detached work and claims follow the [recovery contract](delivery-and-recovery.md).
