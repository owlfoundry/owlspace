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

Enable the enrolled profile with `owlspace daemon runtime-accounts --profile <alias> enable`. Profiles start disabled. An Agent can keep using the Machine's existing native login without enrolling a slot or signing in again; opt-in enables supported observations and account management. Run the same command with `disable` to stop web sign-in and withdraw observations; new work with an unverifiable managed slot is blocked. Provider credentials stay on the Machine.

To add an independent account, use `prepare --provider <harness>` to allocate a private slot, `login --slot <id>` for the native sign-in, then `register --slot <id>` to verify the signed-in binding. Each subcommand follows `owlspace daemon runtime-accounts --profile <alias>`. Use `--region cn|global` for MiniMax Code login. In Kimi Code and Qwen Code, choose `/login` or `/auth` in the native console and exit before registration. The Machine report publishes the slot even without a usage sample; the owner grants it to an Agent separately. The daemon reconciles unconfirmed registrations after a lost response or restart. Disabling reporting defers pending local registrations until re-enabled. Native login opens a prepared, unregistered slot; use a new slot to change accounts.

Use `label --slot <id> --name <label>` to set a short Machine-owner alias without an email address. Use `unregister --slot <id>` to stop using an old slot and free an active registration; the native files stay on disk. Prepare a new slot after an identity becomes invalid and update the Agent's grant explicitly. Slot arguments accept the full ID or its unique last eight characters. See [provider support](harness-playbooks.md#runtime-account-support) and [account selection](../07-daemon-and-agent-integrations.md#runtime-accounts-and-usage).

## Binding reconciliation

Fetch the versioned Machine binding snapshot at startup, reload, reconnect, and after the first carrier becomes routable. Apply only a complete set of [binding pages](../09-http-ws-cli-and-mcp-contracts.md#machine-binding-invalidation) from one version; restart pagination if the version changes. The post-open read closes the gap before invalidations can arrive. Keep one outbound carrier per attached Workspace. Each daemon process uses a fresh `generation`; Core advances `connection_epoch` on admission. Discard older snapshots, apply current bindings and project mappings together, close removed carriers, and stop their admission. Publish the bounded project directory list when it changes; never send history contents.

On [versioned invalidation](../09-http-ws-cli-and-mcp-contracts.md#shared-gatewaycore-contract), use a single coalescing refresh per profile. Acknowledge a version only after reconciling a snapshot at least that new. Retry unapplied snapshots with bounded backoff, and repeat an already applied acknowledgment when the current carrier redelivers it. An idle connected profile does not poll Core; when a valid profile has zero current bindings and no carrier, discover the first binding with backoff. An authentication `401`, including an [owner account suspension](../03-identity-permissions-and-privacy.md#account-suspension-and-restoration), stops retries for that profile. Once the account is restored, run `owlspace daemon reload` or restart the daemon to reconnect with the same unrevoked credentials. A suspended profile does not poll for restoration. Detached work and claims follow the [recovery contract](delivery-and-recovery.md).
