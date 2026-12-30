use std::collections::{HashMap, HashSet};

use owlspace_types::runtime_accounts::{
    AgentRuntimeUsage, MAX_RUNTIME_ACCOUNT_OBSERVATIONS, MachineRuntimeAccounts,
    ReportRuntimeAccounts, RuntimeAccountChoice, RuntimeAccountLink, RuntimeAccountObservation,
    RuntimeAccountPolicy, RuntimeAccountProvider, RuntimeAccountRegistration,
    RuntimeAccountReportReceipt, RuntimeAccountReporting, RuntimeAccountSummary,
    RuntimeLoginProvider, RuntimeNativeLogin, RuntimeQuotaBucket, RuntimeUsageStatus,
    SetRuntimeAccountPolicy, valid_runtime_account_alias,
};
use sqlx::{PgConnection, Postgres, Transaction, types::Json};
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

use super::{Machine, MachineRow, attached, bump_bindings, denied, load_machine, lock_machine};
use crate::{
    auth::{AuthError, AuthService, Result, VerifiedSession},
    authority::{OrgAction, WorkspaceScope},
    presence::Changes,
};

pub(super) const ACCOUNT_TTL: Duration = Duration::minutes(5);

type UsagePolicyRow = (
    Uuid,
    bool,
    Option<Uuid>,
    Option<Vec<Uuid>>,
    Option<Json<RuntimeAccountProvider>>,
    i64,
    Option<Uuid>,
    Uuid,
);

impl AuthService {
    pub(super) async fn lock_runtime_account_owner(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        session: &VerifiedSession,
        scope: WorkspaceScope,
        machine: Machine,
    ) -> Result<MachineRow> {
        let (caller, _) = self.lock_settings_workspace(tx, session, scope).await?;
        let row = lock_machine(tx, machine).await?;
        if row.owner_account_id != caller.account_id || row.kind != "local_daemon" {
            return Err(denied());
        }
        attached(tx, scope, machine.id).await?;
        Ok(row)
    }

    pub(super) async fn fence_runtime_accounts(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        bearer: &str,
    ) -> Result<(Machine, MachineRow)> {
        let machine = self.fence_machine_credential(tx, bearer).await?;
        self.authority
            .check_write_access(tx, machine.organization_id)
            .await?;
        let row = load_machine(tx, machine, false).await?;
        if row.kind != "local_daemon" {
            return Err(denied());
        }
        Ok((machine, row))
    }

    pub(super) async fn runtime_accounts(
        &self,
        session: &VerifiedSession,
        machine: Machine,
    ) -> Result<MachineRuntimeAccounts> {
        let mut tx = self.begin_read().await?;
        let caller = self.recheck_caller(&mut tx, session).await?;
        self.fleet_role(
            &mut tx,
            caller,
            machine.organization_id,
            OrgAction::Discover,
        )
        .await?;
        let row = load_machine(&mut tx, machine, false).await?;
        if row.owner_account_id != caller.account_id || row.kind != "local_daemon" {
            return Err(denied());
        }
        let mut output = MachineRuntimeAccounts {
            device_login_providers: Vec::new(),
            registered_slots: Vec::new(),
            reporting: RuntimeAccountReporting::Unreported,
            accounts: Vec::new(),
        };
        output.registered_slots = sqlx::query_as::<_, (Uuid, Json<RuntimeAccountProvider>)>(
            "SELECT slot_id,to_jsonb(provider) FROM machine_runtime_slots
             WHERE (organization_id,machine_id)=($1,$2) AND unregistered_at IS NULL ORDER BY registration_order",
        )
        .bind(machine.organization_id)
        .bind(machine.id)
        .fetch_all(&mut *tx)
        .await?
        .into_iter()
        .map(|(slot_id, Json(provider))| RuntimeAccountRegistration { slot_id, provider })
        .collect();
        if row.credential_active
            && let Some((remote, enabled, reported_at)) =
                observation(&mut tx, machine, row.credential_version).await?
        {
            let accounts: Vec<Json<RuntimeAccountObservation>> = sqlx::query_scalar(
                "SELECT a.observation FROM machine_runtime_accounts a
                 LEFT JOIN machine_runtime_slots s USING (organization_id, machine_id, slot_id)
                 WHERE (a.organization_id, a.machine_id) = ($1, $2)
                 ORDER BY s.registration_order NULLS LAST, a.slot_id",
            )
            .bind(machine.organization_id)
            .bind(machine.id)
            .fetch_all(&mut *tx)
            .await?;
            let now = database_now(&mut tx).await?;
            let fresh = now - reported_at < ACCOUNT_TTL;
            let online = enabled
                && sqlx::query_scalar::<_, bool>(
                    "SELECT EXISTS (SELECT 1 FROM ws_connections
                     WHERE (organization_id,machine_id,credential_version)=($1,$2,$3)
                     AND kind='machine' AND state='open' AND kick_requested_at IS NULL)",
                )
                .bind(machine.organization_id)
                .bind(machine.id)
                .bind(row.credential_version)
                .fetch_one(&mut *tx)
                .await?;
            let live = fresh && online;
            output.reporting = if !enabled {
                RuntimeAccountReporting::Disabled
            } else if !online {
                RuntimeAccountReporting::Offline
            } else if live {
                output.device_login_providers = remote;
                RuntimeAccountReporting::Enabled
            } else {
                RuntimeAccountReporting::Stale
            };
            output.accounts = accounts
                .into_iter()
                .map(|Json(mut account)| {
                    expire(&mut account, now, reported_at);
                    if !live {
                        account.native_login = None;
                        if account.usage.status == RuntimeUsageStatus::SignedOut {
                            account.usage.status = RuntimeUsageStatus::Unavailable;
                        }
                    }
                    account
                })
                .collect();
        }
        tx.commit().await?;
        Ok(output)
    }

    pub(super) async fn agent_runtime_usage(
        &self,
        session: &VerifiedSession,
        scope: WorkspaceScope,
        machine: Machine,
        agent: Uuid,
    ) -> Result<AgentRuntimeUsage> {
        let mut tx = self.begin_read().await?;
        let actor = self.fleet_read(&mut tx, session, scope, machine.id).await?;
        let (owner, share, desired, allowed, provider, revision, applied, machine_owner): UsagePolicyRow = sqlx::query_as(
            "SELECT a.owner_account_id, a.share_runtime_usage, a.desired_runtime_account, a.allowed_runtime_accounts,
                    to_jsonb(a.runtime_account_provider), a.runtime_account_policy_revision, a.observed_runtime_account,
                    m.owner_account_id
             FROM agents a JOIN machines m ON (m.organization_id, m.id) = (a.organization_id, a.machine_id)
             WHERE (a.organization_id, a.workspace_id, a.machine_id, a.id) = ($1, $2, $3, $4) AND a.removed_at IS NULL AND m.retired_at IS NULL",
        ).bind(scope.organization_id).bind(scope.workspace_id).bind(machine.id).bind(agent)
         .fetch_optional(&mut *tx).await?.ok_or(AuthError::NotFound)?;
        let caller_is_owner = owner == actor.account_id;
        let manages = machine_owner == actor.account_id;
        let mut output = AgentRuntimeUsage {
            share_runtime_usage: (caller_is_owner || manages).then_some(share),
            desired_slot_id: if manages { desired } else { None },
            policy: manages.then(|| RuntimeAccountPolicy {
                revision,
                choice: match allowed {
                    Some(ordered_slot_ids) => RuntimeAccountChoice::Managed {
                        provider: provider.map(|Json(value)| value),
                        ordered_slot_ids,
                        selected_slot_id: desired,
                    },
                    None => RuntimeAccountChoice::NativeDefault,
                },
            }),
            applied_slot_id: if manages { applied } else { None },
            account: None,
        };
        if caller_is_owner || manages || share {
            let row: Option<(Json<RuntimeAccountObservation>, OffsetDateTime)> = sqlx::query_as(
                "SELECT ra.observation, ro.reported_at FROM agents a
                 JOIN machine_runtime_accounts ra ON (ra.organization_id, ra.machine_id, ra.slot_id)
                    = (a.organization_id, a.machine_id, a.observed_runtime_account)
                 JOIN machine_runtime_observations ro ON (ro.organization_id, ro.machine_id) = (ra.organization_id, ra.machine_id)
                 JOIN machines m ON (m.organization_id, m.id, m.credential_version)
                    = (ro.organization_id, ro.machine_id, ro.credential_version)
                 JOIN machine_credentials mc ON (mc.organization_id, mc.machine_id, mc.credential_version)
                    = (m.organization_id, m.id, m.credential_version) AND mc.revoked_at IS NULL
                 JOIN agent_credentials ac ON (ac.organization_id, ac.workspace_id, ac.agent_id, ac.credential_version)
                    = (a.organization_id, a.workspace_id, a.id, a.credential_version) AND ac.revoked_at IS NULL
                 WHERE (a.organization_id, a.workspace_id, a.machine_id, a.id) = ($1, $2, $3, $4)
                    AND m.retired_at IS NULL AND ((a.allowed_runtime_accounts IS NULL AND NOT (ra.observation->>'selectable')::boolean)
                      OR (a.allowed_runtime_accounts IS NOT NULL AND a.desired_runtime_account = ra.slot_id
                          AND (ra.observation->>'selectable')::boolean))
                    AND (a.observed_runtime_state IS NULL OR a.observed_runtime_state #>> '{effective,harness}'
                        = CASE ra.observation->>'provider' WHEN 'mini_max_code' THEN 'minimax-code'
                          ELSE replace(ra.observation->>'provider', '_', '-') END)",
            ).bind(scope.organization_id).bind(scope.workspace_id).bind(machine.id).bind(agent)
             .fetch_optional(&mut *tx).await?;
            if let Some((Json(mut account), reported_at)) = row {
                expire(&mut account, database_now(&mut tx).await?, reported_at);
                output.account = Some(RuntimeAccountSummary {
                    provider: account.provider,
                    usage: account.usage,
                    observed_at: account.observed_at,
                });
            }
        }
        tx.commit().await?;
        Ok(output)
    }

    pub(super) async fn set_usage_sharing(
        &self,
        session: &VerifiedSession,
        scope: WorkspaceScope,
        machine: Machine,
        agent: Uuid,
        share: bool,
    ) -> Result<()> {
        let mut tx = self.begin().await?;
        self.lock_runtime_account_owner(&mut tx, session, scope, machine)
            .await?;
        let result = sqlx::query(
            "UPDATE agents SET share_runtime_usage = $5
             WHERE (organization_id, workspace_id, machine_id, id) = ($1, $2, $3, $4) AND removed_at IS NULL",
        ).bind(scope.organization_id).bind(scope.workspace_id).bind(machine.id).bind(agent).bind(share)
         .execute(&mut *tx).await?;
        if result.rows_affected() == 0 {
            return Err(AuthError::NotFound);
        }
        let mut changes = Changes::default();
        changes.include(scope);
        changes.commit(tx).await?;
        Ok(())
    }

    pub(super) async fn set_runtime_account_policy(
        &self,
        session: &VerifiedSession,
        scope: WorkspaceScope,
        machine: Machine,
        agent: Uuid,
        input: SetRuntimeAccountPolicy,
    ) -> Result<Option<OffsetDateTime>> {
        let mut tx = self.begin().await?;
        self.lock_runtime_account_owner(&mut tx, session, scope, machine)
            .await?;
        let (previous, prior_order, prior_provider, revision): (Option<Uuid>, Option<Vec<Uuid>>, Option<String>, i64) = sqlx::query_as(
            "SELECT desired_runtime_account, allowed_runtime_accounts, runtime_account_provider, runtime_account_policy_revision
             FROM agents WHERE (organization_id, workspace_id, machine_id, id) = ($1, $2, $3, $4) AND removed_at IS NULL FOR UPDATE",
        ).bind(scope.organization_id).bind(scope.workspace_id).bind(machine.id).bind(agent)
         .fetch_optional(&mut *tx).await?.ok_or(AuthError::NotFound)?;
        if revision != input.expected_revision {
            return Err(AuthError::Conflict);
        }
        let (slot, order, provider) = match input.choice {
            RuntimeAccountChoice::NativeDefault => (None, None, None),
            RuntimeAccountChoice::Managed {
                provider,
                ordered_slot_ids,
                selected_slot_id,
            } => {
                let provider = provider.ok_or(AuthError::InvalidInput)?;
                let unique = ordered_slot_ids.iter().collect::<HashSet<_>>();
                if !provider.supports_local_registration()
                    || unique.len() != ordered_slot_ids.len()
                    || unique.len() > 32
                    || selected_slot_id.is_some_and(|slot| !unique.contains(&slot))
                {
                    return Err(AuthError::Conflict);
                }
                let recognized: i64 = sqlx::query_scalar(
                    "SELECT count(*) FROM machine_runtime_slots WHERE (organization_id, machine_id, provider) = ($1, $2, $3)
                     AND slot_id = ANY($4) AND unregistered_at IS NULL",
                ).bind(machine.organization_id).bind(machine.id).bind(provider.key()).bind(&ordered_slot_ids)
                 .fetch_one(&mut *tx).await?;
                if usize::try_from(recognized).ok() != Some(unique.len()) {
                    return Err(AuthError::Conflict);
                }
                (
                    selected_slot_id,
                    Some(ordered_slot_ids),
                    Some(provider.key()),
                )
            }
        };
        if previous == slot && prior_order == order && prior_provider.as_deref() == provider {
            tx.commit().await?;
            return Ok(None);
        }
        let execution_changed = previous != slot
            || prior_order.is_some() != order.is_some()
            || prior_provider.as_deref() != provider;
        sqlx::query(
            "UPDATE agents SET desired_runtime_account = $5, allowed_runtime_accounts = $6,
                runtime_account_provider = $7, runtime_account_policy_revision = runtime_account_policy_revision + 1,
                runtime_account_generation = runtime_account_generation + CASE WHEN $8 THEN 1 ELSE 0 END,
                observed_runtime_account = CASE WHEN $8 THEN NULL ELSE observed_runtime_account END
             WHERE (organization_id, workspace_id, machine_id, id) = ($1, $2, $3, $4)",
        ).bind(scope.organization_id).bind(scope.workspace_id).bind(machine.id).bind(agent)
         .bind(slot).bind(order).bind(provider).bind(execution_changed).execute(&mut *tx).await?;
        let wake = bump_bindings(&mut tx, machine).await?;
        let mut changes = Changes::default();
        changes.include(scope);
        changes.commit(tx).await?;
        Ok(Some(wake))
    }

    pub(super) async fn report_runtime_accounts(
        &self,
        bearer: &str,
        mut report: ReportRuntimeAccounts,
    ) -> Result<RuntimeAccountReportReceipt> {
        validate(&report)?;
        let mut tx = self.begin().await?;
        let (machine, row) = self.fence_runtime_accounts(&mut tx, bearer).await?;
        let version: i64 = sqlx::query_scalar(
            "SELECT binding_version FROM machines WHERE (organization_id, id) = ($1, $2)",
        )
        .bind(machine.organization_id)
        .bind(machine.id)
        .fetch_one(&mut *tx)
        .await?;
        if version != report.binding_version {
            return Err(AuthError::Conflict);
        }
        let updated = sqlx::query(
            "INSERT INTO machine_runtime_observations VALUES ($1, $2, $3, $4, $5, $6, statement_timestamp())
             ON CONFLICT (organization_id, machine_id) DO UPDATE SET credential_version = EXCLUDED.credential_version,
                report_sequence = EXCLUDED.report_sequence, device_login_providers = EXCLUDED.device_login_providers,
                enabled = EXCLUDED.enabled, reported_at = EXCLUDED.reported_at
             WHERE machine_runtime_observations.credential_version < EXCLUDED.credential_version
                OR (machine_runtime_observations.credential_version = EXCLUDED.credential_version
                    AND machine_runtime_observations.report_sequence < EXCLUDED.report_sequence)",
        ).bind(machine.organization_id).bind(machine.id).bind(row.credential_version).bind(report.sequence)
         .bind(Json(&report.device_login_providers)).bind(report.enabled).execute(&mut *tx).await?;
        if updated.rows_affected() == 0 {
            return Err(AuthError::Conflict);
        }
        let now = database_now(&mut tx).await?;
        if report
            .accounts
            .iter()
            .any(|account| account.observed_at > now.unix_timestamp() + 60)
        {
            return Err(AuthError::InvalidInput);
        }
        super::device_login::expire(&mut tx, machine, row.credential_version, true).await?;
        super::device_login::cancel_unsupported(&mut tx, machine, &report.device_login_providers)
            .await?;
        let receipt = self
            .authorize_reported_slots(&mut tx, machine, &row, &mut report, now)
            .await?;
        let slots: HashSet<_> = report
            .accounts
            .iter()
            .map(|account| account.slot_id)
            .collect();
        report.links.retain(|link| slots.contains(&link.slot_id));
        replace_runtime_directory(&mut tx, machine, &report.accounts).await?;
        update_runtime_links(&mut tx, machine, &report.links).await?;
        tx.commit().await?;
        Ok(receipt)
    }

    async fn authorize_reported_slots(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        machine: Machine,
        row: &MachineRow,
        report: &mut ReportRuntimeAccounts,
        now: OffsetDateTime,
    ) -> Result<RuntimeAccountReportReceipt> {
        // Keep a tombstone under the original slot ID; the old Agent allow-list never grants a replacement.
        if !report.unregistered_slots.is_empty() {
            sqlx::query("UPDATE machine_runtime_slots SET unregistered_at = $4
                WHERE (organization_id,machine_id)=($1,$2) AND slot_id = ANY($3) AND unregistered_at IS NULL")
                .bind(machine.organization_id).bind(machine.id).bind(&report.unregistered_slots).bind(now)
                .execute(&mut **tx).await?;
        }
        // Only the enrolled Machine may assert local verification. Keep that gate
        // separate from the remote device-login receipt and from quota observations.
        for registration in &report.local_registrations {
            sqlx::query("INSERT INTO machine_runtime_slots (organization_id,machine_id,slot_id,provider)
                SELECT $1,$2,$3,$4 WHERE (SELECT count(*) FROM machine_runtime_slots WHERE (organization_id,machine_id)=($1,$2) AND unregistered_at IS NULL) < 32
                AND NOT EXISTS (SELECT 1 FROM runtime_device_logins WHERE (organization_id,machine_id,id)=($1,$2,$3))
                ON CONFLICT (organization_id,machine_id,slot_id) DO NOTHING")
                .bind(machine.organization_id).bind(machine.id).bind(registration.slot_id).bind(registration.provider.key())
                .execute(&mut **tx).await?;
        }
        let candidates: Vec<_> = report
            .accounts
            .iter()
            .filter(|account| account.selectable)
            .map(|account| account.slot_id)
            .chain(report.unconfirmed_slots.iter().copied())
            .collect();
        let mut receipt = RuntimeAccountReportReceipt {
            unregistered_slots: report.unregistered_slots.clone(),
            ..Default::default()
        };
        if candidates.is_empty() {
            return Ok(receipt);
        }
        let known: Vec<(Uuid, Json<RuntimeAccountProvider>)> = sqlx::query_as(
            "SELECT slot_id, to_jsonb(provider) FROM machine_runtime_slots
             WHERE (organization_id, machine_id) = ($1, $2) AND slot_id = ANY($3) AND unregistered_at IS NULL",
        )
        .bind(machine.organization_id)
        .bind(machine.id)
        .bind(&candidates)
        .fetch_all(&mut **tx)
        .await?;
        let mut known: HashMap<_, _> = known
            .into_iter()
            .map(|(id, Json(provider))| (id, provider))
            .collect();
        // Only the single live operation may add proof. A durable proof takes
        // priority over the operation record, which can be removed independently.
        let live: Option<(Uuid, String)> = sqlx::query_as(
            "SELECT id, status FROM runtime_device_logins WHERE (organization_id, machine_id) = ($1, $2)
             AND status IN ('pending', 'running', 'publishing')",
        )
        .bind(machine.organization_id).bind(machine.id)
        .fetch_optional(&mut **tx).await?;
        let mut pending = live.map(|(slot, status)| (slot, status == "publishing"));
        if let Some((slot, true)) = pending
            && let Some(provider) = report
                .accounts
                .iter()
                .find(|account| {
                    account.selectable
                        && account.slot_id == slot
                        && now.unix_timestamp() - account.observed_at < ACCOUNT_TTL.whole_seconds()
                })
                .and_then(|account| RuntimeLoginProvider::for_account(account.provider))
        {
            if self
                .confirm_published_slot(tx, machine, row.owner_account_id, slot, provider)
                .await?
            {
                known.insert(slot, provider.account());
                pending = None;
            } else {
                // A failed confirmation can itself mark the operation cancelled or expired.
                pending = sqlx::query_scalar(
                    "SELECT id FROM runtime_device_logins
                    WHERE (organization_id, machine_id, id) = ($1, $2, $3) AND status = 'publishing'",
                )
                .bind(machine.organization_id)
                .bind(machine.id)
                .bind(slot)
                .fetch_optional(&mut **tx)
                .await?
                .map(|id| (id, true));
            }
        }
        report.accounts.retain(|account| {
            !account.selectable
                || known
                    .get(&account.slot_id)
                    .is_some_and(|provider| *provider == account.provider)
        });
        for &slot in &report.unconfirmed_slots {
            if known.contains_key(&slot) {
                receipt.confirmed_slots.push(slot);
            } else if pending.is_none_or(|(id, _)| id != slot) {
                receipt.rejected_slots.push(slot);
            }
        }
        Ok(receipt)
    }
}

async fn replace_runtime_directory(
    db: &mut PgConnection,
    machine: Machine,
    accounts: &[RuntimeAccountObservation],
) -> Result<()> {
    sqlx::query("WITH incoming AS (SELECT value AS observation, (value->>'slot_id')::uuid AS slot_id FROM jsonb_array_elements($3)),
        removed AS (DELETE FROM machine_runtime_accounts a WHERE (a.organization_id, a.machine_id) = ($1, $2)
            AND NOT EXISTS (SELECT 1 FROM incoming i WHERE i.slot_id = a.slot_id))
        INSERT INTO machine_runtime_accounts AS a (organization_id, machine_id, slot_id, observation)
        SELECT $1, $2, i.slot_id, i.observation FROM incoming i
        ON CONFLICT (organization_id, machine_id, slot_id) DO UPDATE SET observation = EXCLUDED.observation
        WHERE a.observation IS DISTINCT FROM EXCLUDED.observation")
        .bind(machine.organization_id).bind(machine.id).bind(Json(accounts)).execute(db).await?;
    Ok(())
}

async fn update_runtime_links(
    db: &mut PgConnection,
    machine: Machine,
    links: &[RuntimeAccountLink],
) -> Result<()> {
    let invalid: bool = sqlx::query_scalar("WITH incoming AS (
        SELECT * FROM jsonb_to_recordset($3) AS i(workspace_id uuid, agent_id uuid, slot_id uuid)
    ), matched AS (
        SELECT i.*, EXISTS (SELECT 1 FROM agent_credentials c WHERE c.revoked_at IS NULL AND
            (c.organization_id, c.workspace_id, c.agent_id, c.credential_version)
              = (a.organization_id, a.workspace_id, a.id, a.credential_version)) AS credential_active
        FROM incoming i JOIN agents a ON (a.organization_id, a.workspace_id, a.machine_id, a.id) = ($1, i.workspace_id, $2, i.agent_id)
        JOIN machine_runtime_accounts ra ON (ra.organization_id, ra.machine_id, ra.slot_id) = ($1, $2, i.slot_id)
        JOIN workspace_machines b ON (b.organization_id, b.workspace_id, b.machine_id) = (a.organization_id, a.workspace_id, a.machine_id)
        JOIN workspaces w ON (w.organization_id, w.id) = (b.organization_id, b.workspace_id)
        WHERE a.removed_at IS NULL AND b.detached_at IS NULL AND w.status <> 'deleted'
            AND ((a.allowed_runtime_accounts IS NULL AND NOT (ra.observation->>'selectable')::boolean)
              OR (a.allowed_runtime_accounts IS NOT NULL AND a.desired_runtime_account = i.slot_id
                  AND (ra.observation->>'selectable')::boolean))
    ), desired AS (
        SELECT a.workspace_id, a.id, m.slot_id
        FROM agents a LEFT JOIN matched m ON (m.workspace_id, m.agent_id) = (a.workspace_id, a.id) AND m.credential_active
        WHERE (a.organization_id, a.machine_id) = ($1, $2) AND a.observed_runtime_account IS DISTINCT FROM m.slot_id
    ), changed AS (
        UPDATE agents a SET observed_runtime_account = d.slot_id FROM desired d
        WHERE (a.organization_id, a.workspace_id, a.machine_id, a.id) = ($1, d.workspace_id, $2, d.id)
    ) SELECT (SELECT count(*) FROM incoming) <> (SELECT count(*) FROM matched)")
        .bind(machine.organization_id).bind(machine.id).bind(Json(links)).fetch_one(db).await?;
    if invalid {
        Err(AuthError::Conflict)
    } else {
        Ok(())
    }
}

async fn observation(
    db: &mut PgConnection,
    machine: Machine,
    credential_version: i64,
) -> Result<Option<(Vec<RuntimeLoginProvider>, bool, OffsetDateTime)>> {
    let result: Option<(Json<Vec<RuntimeLoginProvider>>, bool, OffsetDateTime)> = sqlx::query_as(
        "SELECT device_login_providers, enabled, reported_at FROM machine_runtime_observations
        WHERE (organization_id, machine_id, credential_version) = ($1, $2, $3)",
    )
    .bind(machine.organization_id)
    .bind(machine.id)
    .bind(credential_version)
    .fetch_optional(db)
    .await?;
    Ok(result.map(|(Json(providers), enabled, at)| (providers, enabled, at)))
}

pub(super) async fn remote_login_enabled(
    db: &mut PgConnection,
    machine: Machine,
    credential_version: i64,
    provider: RuntimeLoginProvider,
) -> Result<bool> {
    if let Some((providers, true, time)) = observation(db, machine, credential_version).await? {
        return Ok(providers.contains(&provider) && database_now(db).await? - time < ACCOUNT_TTL);
    }
    Ok(false)
}

async fn database_now(db: &mut PgConnection) -> Result<OffsetDateTime> {
    Ok(sqlx::query_scalar("SELECT statement_timestamp()")
        .fetch_one(db)
        .await?)
}

fn expire(
    account: &mut RuntimeAccountObservation,
    now: OffsetDateTime,
    reported_at: OffsetDateTime,
) {
    let usage = &mut account.usage;
    if now - reported_at >= ACCOUNT_TTL
        || now.unix_timestamp() - account.observed_at >= ACCOUNT_TTL.whole_seconds()
    {
        account.selectable = false;
        account.native_login = None;
        usage.status = RuntimeUsageStatus::Expired;
        usage.windows.clear();
        usage.balance = None;
        usage.credits = None;
    } else if usage.status == RuntimeUsageStatus::Available {
        usage.windows.retain(|window| {
            window
                .resets_at
                .is_none_or(|reset| reset > now.unix_timestamp())
        });
        if usage.windows.is_empty() && usage.balance.is_none() && usage.credits.is_none() {
            usage.status = RuntimeUsageStatus::Expired;
        }
    }
}

fn valid_amount(value: &str) -> bool {
    let (whole, fraction) = value.split_once('.').unwrap_or((value, "0"));
    !whole.is_empty()
        && whole.len() <= 12
        && whole.bytes().all(|b| b.is_ascii_digit())
        && !fraction.is_empty()
        && fraction.len() <= 6
        && fraction.bytes().all(|b| b.is_ascii_digit())
}

fn validate(report: &ReportRuntimeAccounts) -> Result<()> {
    if report.binding_version < 0
        || report.sequence <= 0
        || report.accounts.len() > MAX_RUNTIME_ACCOUNT_OBSERVATIONS
        || report.links.len() > 256
        || report.local_registrations.len() > 32
        || report.unregistered_slots.len() > 32
        || report
            .unregistered_slots
            .iter()
            .any(|id| id.is_nil() || report.unconfirmed_slots.contains(id))
        || report.local_registrations.iter().any(|r| {
            r.slot_id.get_version_num() != 8
                || !r.provider.supports_local_registration()
                || !report.unconfirmed_slots.contains(&r.slot_id)
        })
        || report
            .local_registrations
            .iter()
            .map(|r| r.slot_id)
            .collect::<HashSet<_>>()
            .len()
            != report.local_registrations.len()
        || report.unconfirmed_slots.len() > 32
        || report.unconfirmed_slots.iter().any(Uuid::is_nil)
        || report
            .unconfirmed_slots
            .iter()
            .collect::<HashSet<_>>()
            .len()
            != report.unconfirmed_slots.len()
        || report
            .device_login_providers
            .iter()
            .collect::<HashSet<_>>()
            .len()
            != report.device_login_providers.len()
        || (!report.enabled
            && (!report.device_login_providers.is_empty()
                || !report.accounts.is_empty()
                || !report.links.is_empty()
                || !report.local_registrations.is_empty()))
    {
        return Err(AuthError::InvalidInput);
    }
    let mut accounts = HashMap::new();
    for account in &report.accounts {
        let usage = &account.usage;
        if account.slot_id.is_nil()
            || account.observed_at <= 0
            || accounts.insert(account.slot_id, account).is_some()
            || account.native_login.is_some_and(|login| {
                account.selectable
                    || (login == RuntimeNativeLogin::SignedOut)
                        != (usage.status == RuntimeUsageStatus::SignedOut)
            })
            || account
                .alias
                .as_deref()
                .is_some_and(|alias| !account.selectable || !valid_runtime_account_alias(alias))
            || usage.status == RuntimeUsageStatus::Expired
            || usage.windows.len() > 8
            || usage
                .balance
                .as_ref()
                .is_some_and(|balance| !valid_amount(&balance.amount))
            || usage
                .credits
                .as_deref()
                .is_some_and(|credits| !valid_amount(credits))
            || (usage.status == RuntimeUsageStatus::Available)
                != (!usage.windows.is_empty() || usage.balance.is_some() || usage.credits.is_some())
            || usage.windows.iter().any(|w| {
                w.used_percent.map_or_else(
                    || {
                        (account.provider, w.bucket)
                            != (
                                RuntimeAccountProvider::QwenCode,
                                Some(RuntimeQuotaBucket::QwenPlan),
                            )
                    },
                    |percent| !(0.0..=100.0).contains(&percent),
                ) || w
                    .duration_minutes
                    .is_some_and(|duration| !(1..=525_600).contains(&duration))
                    || w.resets_at
                        .is_some_and(|reset| !(0..=253_402_300_799).contains(&reset))
            })
        {
            return Err(AuthError::InvalidInput);
        }
    }
    let mut targets = HashSet::new();
    for link in &report.links {
        if !accounts.contains_key(&link.slot_id)
            || !targets.insert((link.workspace_id, link.agent_id))
        {
            return Err(AuthError::InvalidInput);
        }
    }
    Ok(())
}
