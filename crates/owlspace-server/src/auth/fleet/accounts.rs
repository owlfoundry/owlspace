use std::collections::{HashMap, HashSet};

use owlspace_types::runtime_accounts::{
    AgentRuntimeUsage, MachineRuntimeAccounts, ReportRuntimeAccounts, RuntimeAccountLink,
    RuntimeAccountObservation, RuntimeAccountProvider, RuntimeAccountReportReceipt,
    RuntimeAccountReporting, RuntimeAccountSummary, RuntimeLoginProvider, RuntimeQuotaBucket,
    RuntimeUsageStatus, valid_runtime_account_alias,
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
            reporting: RuntimeAccountReporting::Unreported,
            accounts: Vec::new(),
        };
        if row.credential_active
            && let Some((remote, enabled, reported_at)) =
                observation(&mut tx, machine, row.credential_version).await?
        {
            let accounts: Vec<Json<RuntimeAccountObservation>> = sqlx::query_scalar(
                "SELECT observation FROM machine_runtime_accounts
                 WHERE (organization_id, machine_id) = ($1, $2) ORDER BY slot_id",
            )
            .bind(machine.organization_id)
            .bind(machine.id)
            .fetch_all(&mut *tx)
            .await?;
            let now = database_now(&mut tx).await?;
            let fresh = now - reported_at < ACCOUNT_TTL;
            if fresh && enabled {
                output.device_login_providers = remote;
            }
            output.reporting = if !enabled {
                RuntimeAccountReporting::Disabled
            } else if fresh {
                RuntimeAccountReporting::Enabled
            } else {
                RuntimeAccountReporting::Stale
            };
            output.accounts = accounts
                .into_iter()
                .map(|Json(mut account)| {
                    expire(&mut account, now, reported_at);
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
        let (owner, share, desired): (Uuid, bool, Option<Uuid>) = sqlx::query_as(
            "SELECT owner_account_id, share_runtime_usage, desired_runtime_account FROM agents
             WHERE (organization_id, workspace_id, machine_id, id) = ($1, $2, $3, $4) AND removed_at IS NULL",
        ).bind(scope.organization_id).bind(scope.workspace_id).bind(machine.id).bind(agent)
         .fetch_optional(&mut *tx).await?.ok_or(AuthError::NotFound)?;
        let caller_is_owner = owner == actor.account_id;
        let mut output = AgentRuntimeUsage {
            share_runtime_usage: caller_is_owner.then_some(share),
            desired_slot_id: if caller_is_owner { desired } else { None },
            account: None,
        };
        if caller_is_owner || share {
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
                    AND (a.desired_runtime_account IS NULL OR a.desired_runtime_account = ra.slot_id)
                    AND (a.observed_runtime_state IS NULL OR a.observed_runtime_state #>> '{effective,harness}'
                        = replace(ra.observation->>'provider', '_', '-'))",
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

    pub(super) async fn select_runtime_account(
        &self,
        session: &VerifiedSession,
        scope: WorkspaceScope,
        machine: Machine,
        agent: Uuid,
        slot: Option<Uuid>,
    ) -> Result<Option<OffsetDateTime>> {
        let mut tx = self.begin().await?;
        let row = self
            .lock_runtime_account_owner(&mut tx, session, scope, machine)
            .await?;
        let (previous, harness): (Option<Uuid>, Option<String>) = sqlx::query_as(
            "SELECT desired_runtime_account, observed_runtime_state #>> '{effective,harness}' FROM agents
             WHERE (organization_id, workspace_id, machine_id, id) = ($1, $2, $3, $4) AND removed_at IS NULL",
        ).bind(scope.organization_id).bind(scope.workspace_id).bind(machine.id).bind(agent)
         .fetch_optional(&mut *tx).await?.ok_or(AuthError::NotFound)?;
        if previous == slot {
            tx.commit().await?;
            return Ok(None);
        }
        if let Some(slot) = slot {
            if !row.credential_active {
                return Err(AuthError::Conflict);
            }
            let value: Option<Json<RuntimeAccountObservation>> = sqlx::query_scalar(
                "SELECT observation FROM machine_runtime_accounts WHERE (organization_id, machine_id, slot_id) = ($1, $2, $3)",
            ).bind(machine.organization_id).bind(machine.id).bind(slot).fetch_optional(&mut *tx).await?;
            let now = database_now(&mut tx).await?;
            let provider = value
                .and_then(|Json(mut value)| {
                    expire(&mut value, now, now);
                    value
                        .selectable
                        .then(|| RuntimeLoginProvider::for_account(value.provider))
                        .flatten()
                })
                .filter(|provider| harness.as_deref() == Some(provider.harness()))
                .ok_or(AuthError::Conflict)?;
            if !remote_login_enabled(&mut tx, machine, row.credential_version, provider).await? {
                return Err(AuthError::Conflict);
            }
        }
        sqlx::query(
            "UPDATE agents SET desired_runtime_account = $5, observed_runtime_account = NULL,
                runtime_account_generation = runtime_account_generation + 1
             WHERE (organization_id, workspace_id, machine_id, id) = ($1, $2, $3, $4)",
        )
        .bind(scope.organization_id)
        .bind(scope.workspace_id)
        .bind(machine.id)
        .bind(agent)
        .bind(slot)
        .execute(&mut *tx)
        .await?;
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
        let candidates: Vec<_> = report
            .accounts
            .iter()
            .filter(|account| account.selectable)
            .map(|account| account.slot_id)
            .chain(report.unconfirmed_slots.iter().copied())
            .collect();
        let mut receipt = RuntimeAccountReportReceipt::default();
        if candidates.is_empty() {
            return Ok(receipt);
        }
        let known: Vec<(Uuid, Json<RuntimeLoginProvider>)> = sqlx::query_as(
            "SELECT slot_id, to_jsonb(provider) FROM machine_runtime_slots
             WHERE (organization_id, machine_id) = ($1, $2) AND slot_id = ANY($3)",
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
                known.insert(slot, provider);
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
                    .is_some_and(|provider| provider.account() == account.provider)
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
        JOIN workspace_machines b ON (b.organization_id, b.workspace_id, b.machine_id) = (a.organization_id, a.workspace_id, a.machine_id)
        JOIN workspaces w ON (w.organization_id, w.id) = (b.organization_id, b.workspace_id)
        WHERE a.removed_at IS NULL AND b.detached_at IS NULL AND w.status <> 'deleted'
            AND (a.desired_runtime_account IS NULL OR a.desired_runtime_account = i.slot_id)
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
        || report.accounts.len() > 32
        || report.links.len() > 256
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
                || !report.links.is_empty()))
    {
        return Err(AuthError::InvalidInput);
    }
    let mut accounts = HashMap::new();
    for account in &report.accounts {
        let usage = &account.usage;
        if account.slot_id.is_nil()
            || account.observed_at <= 0
            || accounts.insert(account.slot_id, account).is_some()
            || (account.selectable
                && RuntimeLoginProvider::for_account(account.provider)
                    .is_none_or(|provider| !report.device_login_providers.contains(&provider)))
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
