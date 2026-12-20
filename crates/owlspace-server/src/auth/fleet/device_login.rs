use owlspace_types::runtime_accounts::{
    RuntimeDeviceChallenge, RuntimeDevicePage, RuntimeLogin, RuntimeLoginClaim,
    RuntimeLoginProvider, RuntimeLoginStatus, RuntimeLoginUpdate,
};
use sqlx::{PgConnection, Postgres, Transaction, types::Json};
use time::OffsetDateTime;
use uuid::Uuid;

use super::{Machine, accounts::remote_login_enabled, bump_bindings};
use crate::{
    auth::{AuthError, AuthService, Result, VerifiedSession},
    authority::{HumanCaller, WorkspaceAction, WorkspaceScope},
};

#[derive(Clone, Copy, PartialEq)]
pub(super) enum BrowserLoginAction {
    Start(RuntimeLoginProvider),
    Renew,
    Cancel,
}

#[derive(sqlx::FromRow)]
struct LoginRow {
    id: Uuid,
    workspace_id: Uuid,
    session_id: Uuid,
    status: String,
    user_code: Option<String>,
    provider: Json<RuntimeLoginProvider>,
    verification_page: Option<Json<RuntimeDevicePage>>,
    claim_id: Option<Uuid>,
}

impl LoginRow {
    fn active(&self) -> bool {
        matches!(self.status.as_str(), "pending" | "running" | "publishing")
    }

    fn browser_view(self) -> Result<RuntimeLogin> {
        let status = match self.status.as_str() {
            "pending" => RuntimeLoginStatus::Pending,
            "running" => RuntimeLoginStatus::Running,
            "publishing" => RuntimeLoginStatus::Publishing,
            "succeeded" => RuntimeLoginStatus::Succeeded,
            "failed" => RuntimeLoginStatus::Failed,
            "cancelled" => RuntimeLoginStatus::Cancelled,
            "expired" => RuntimeLoginStatus::Expired,
            _ => return Err(AuthError::Internal),
        };
        Ok(RuntimeLogin {
            provider: self.provider.0,
            status,
            challenge: self
                .user_code
                .zip(self.verification_page)
                .map(|(user_code, Json(page))| RuntimeDeviceChallenge { page, user_code }),
        })
    }
}

impl AuthService {
    pub(super) async fn browser_runtime_login(
        &self,
        session: &VerifiedSession,
        scope: WorkspaceScope,
        machine: Machine,
        id: Uuid,
        action: BrowserLoginAction,
    ) -> Result<(RuntimeLogin, Option<OffsetDateTime>)> {
        if id.is_nil() {
            return Err(AuthError::InvalidInput);
        }
        let mut tx = self.begin().await?;
        let machine_row = self
            .lock_runtime_account_owner(&mut tx, session, scope, machine)
            .await?;
        let version = machine_row.credential_version;
        expire(&mut tx, machine, version, machine_row.credential_active).await?;
        let session_id = session.session_id();
        let mut wake = None;
        if let Some(previous) = lookup(&mut tx, machine, id).await? {
            if previous.workspace_id != scope.workspace_id || previous.session_id != session_id {
                return Err(AuthError::NotFound);
            }
            if let BrowserLoginAction::Start(provider) = action
                && provider != previous.provider.0
            {
                return Err(AuthError::Conflict);
            }
            if previous.active() {
                if action == BrowserLoginAction::Cancel {
                    transition(&mut tx, machine, &previous, "cancelled").await?;
                } else if previous.user_code.is_none() && previous.status != "publishing" {
                    sqlx::query("UPDATE runtime_device_logins
                        SET browser_until = LEAST(deadline, clock_timestamp() + interval '20 seconds')
                        WHERE (organization_id, machine_id, id) = ($1, $2, $3) AND LEAST(deadline, browser_until, claim_until) > clock_timestamp()")
                        .bind(machine.organization_id).bind(machine.id).bind(id).execute(&mut *tx).await?;
                }
                expire(&mut tx, machine, version, machine_row.credential_active).await?;
            }
        } else if let BrowserLoginAction::Start(provider) = action {
            let now: OffsetDateTime = sqlx::query_scalar("SELECT clock_timestamp()")
                .fetch_one(&mut *tx)
                .await?;
            let issued_millis =
                i128::try_from(id.as_u128() >> 80).map_err(|_| AuthError::InvalidInput)?;
            let age = now.unix_timestamp_nanos() / 1_000_000 - issued_millis;
            if id.get_version_num() != 7 || !(-60_000..=300_000).contains(&age) {
                return Err(AuthError::InvalidInput);
            }
            if !machine_row.credential_active
                || !remote_login_enabled(&mut tx, machine, version, provider).await?
            {
                return Err(AuthError::Conflict);
            }
            let inserted = sqlx::query(
                "INSERT INTO runtime_device_logins (organization_id, machine_id, id, workspace_id, session_id, credential_version, provider, status, deadline, browser_until)
                 VALUES ($1, $2, $3, $4, $5, $6, $7, 'pending', clock_timestamp() + interval '5 minutes', clock_timestamp() + interval '20 seconds')
                 ON CONFLICT DO NOTHING",
            ).bind(machine.organization_id).bind(machine.id).bind(id).bind(scope.workspace_id).bind(session_id).bind(version).bind(provider.key())
             .execute(&mut *tx).await?;
            if inserted.rows_affected() == 0 {
                return Err(AuthError::Conflict);
            }
            wake = Some(bump_bindings(&mut tx, machine).await?);
        } else {
            return Err(AuthError::NotFound);
        }
        let row = lookup(&mut tx, machine, id)
            .await?
            .ok_or(AuthError::Internal)?;
        tx.commit().await?;
        Ok((row.browser_view()?, wake))
    }

    pub(super) async fn claim_runtime_login(
        &self,
        bearer: &str,
    ) -> Result<Option<RuntimeLoginClaim>> {
        let mut tx = self.begin().await?;
        let (machine, row) = self.fence_runtime_accounts(&mut tx, bearer).await?;
        expire(&mut tx, machine, row.credential_version, true).await?;
        let pending: Option<LoginRow> = sqlx::query_as(
            "SELECT id, workspace_id, session_id, status, user_code, claim_id, to_jsonb(provider) AS provider, verification_page FROM runtime_device_logins
             WHERE (organization_id, machine_id) = ($1, $2) AND status = 'pending' FOR UPDATE",
        ).bind(machine.organization_id).bind(machine.id).fetch_optional(&mut *tx).await?;
        let Some(pending) = pending else {
            tx.commit().await?;
            return Ok(None);
        };
        if !remote_login_enabled(&mut tx, machine, row.credential_version, pending.provider.0)
            .await?
            || !self
                .login_write_access(&mut tx, machine, row.owner_account_id, &pending)
                .await?
        {
            transition(&mut tx, machine, &pending, "cancelled").await?;
            tx.commit().await?;
            return Ok(None);
        }
        let claim_id = Uuid::new_v4();
        let changed = sqlx::query("UPDATE runtime_device_logins SET status = 'running', claim_id = $4,
                claim_until = LEAST(deadline, clock_timestamp() + interval '20 seconds')
                WHERE (organization_id, machine_id, id) = ($1, $2, $3) AND status = 'pending' AND LEAST(deadline, browser_until, claim_until) > clock_timestamp()")
            .bind(machine.organization_id).bind(machine.id).bind(pending.id).bind(claim_id).execute(&mut *tx).await?;
        tx.commit().await?;
        Ok((changed.rows_affected() == 1).then_some(RuntimeLoginClaim {
            provider: pending.provider.0,
            operation_id: pending.id,
            claim_id,
        }))
    }

    pub(super) async fn update_runtime_login(
        &self,
        bearer: &str,
        id: Uuid,
        update: RuntimeLoginUpdate,
    ) -> Result<()> {
        let claim = match &update {
            RuntimeLoginUpdate::Renew { claim_id }
            | RuntimeLoginUpdate::Challenge { claim_id, .. }
            | RuntimeLoginUpdate::Prepared { claim_id }
            | RuntimeLoginUpdate::Failed { claim_id } => *claim_id,
        };
        if let RuntimeLoginUpdate::Challenge { challenge, .. } = &update
            && !valid_user_code(&challenge.user_code)
        {
            return Err(AuthError::InvalidInput);
        }
        let mut tx = self.begin().await?;
        let (machine, row) = self.fence_runtime_accounts(&mut tx, bearer).await?;
        expire(&mut tx, machine, row.credential_version, true).await?;
        let current = lookup(&mut tx, machine, id)
            .await?
            .ok_or(AuthError::NotFound)?;
        if current.claim_id != Some(claim) {
            return Err(AuthError::Conflict);
        }
        if !current.active() {
            tx.commit().await?;
            return match (current.status.as_str(), update) {
                ("failed", RuntimeLoginUpdate::Failed { .. }) => Ok(()),
                _ => Err(AuthError::Conflict),
            };
        }
        if !remote_login_enabled(&mut tx, machine, row.credential_version, current.provider.0)
            .await?
            || !self
                .login_write_access(&mut tx, machine, row.owner_account_id, &current)
                .await?
        {
            transition(&mut tx, machine, &current, "cancelled").await?;
            tx.commit().await?;
            return Err(AuthError::Conflict);
        }
        let changed = match update {
            RuntimeLoginUpdate::Prepared { .. } if current.status == "publishing" => {
                sqlx::query_scalar::<_, bool>("SELECT LEAST(deadline, browser_until, claim_until) > clock_timestamp() FROM runtime_device_logins
                    WHERE (organization_id, machine_id, id) = ($1, $2, $3)")
                    .bind(machine.organization_id).bind(machine.id).bind(id).fetch_one(&mut *tx).await?
            }
            RuntimeLoginUpdate::Prepared { .. } if current.status == "running" && current.user_code.is_some() => {
                // Native readback authorizes staging. A fresh directory report is the only success transition.
                sqlx::query("UPDATE runtime_device_logins SET status = 'publishing', user_code = NULL, verification_page = NULL,
                      claim_until = LEAST(deadline, clock_timestamp() + interval '90 seconds')
                      WHERE (organization_id, machine_id, id) = ($1, $2, $3) AND LEAST(deadline, browser_until, claim_until) > clock_timestamp()")
                    .bind(machine.organization_id).bind(machine.id).bind(id).execute(&mut *tx).await?.rows_affected() == 1
            }
            RuntimeLoginUpdate::Failed { .. } => transition(&mut tx, machine, &current, "failed").await?,
            RuntimeLoginUpdate::Challenge { challenge, .. } if current.status == "running" => {
                if challenge.page.provider() != current.provider.0 || current.user_code.as_ref().is_some_and(|code| *code != challenge.user_code) || current.verification_page.is_some_and(|page| page.0 != challenge.page) {
                    return Err(AuthError::Conflict);
                }
                // The user can now leave the tab to complete the official flow. The native claim
                // and initiating session, authorization and overall deadline still fence it.
                sqlx::query("UPDATE runtime_device_logins SET user_code = $4, verification_page = $5, browser_until = deadline,
                      claim_until = LEAST(deadline, clock_timestamp() + interval '20 seconds')
                      WHERE (organization_id, machine_id, id) = ($1, $2, $3) AND LEAST(deadline, browser_until, claim_until) > clock_timestamp()")
                    .bind(machine.organization_id).bind(machine.id).bind(id).bind(challenge.user_code).bind(Json(challenge.page))
                    .execute(&mut *tx).await?.rows_affected() == 1
            }
            RuntimeLoginUpdate::Renew { .. } if current.status == "running" => {
                sqlx::query("UPDATE runtime_device_logins SET claim_until = LEAST(deadline, clock_timestamp() + interval '20 seconds')
                      WHERE (organization_id, machine_id, id) = ($1, $2, $3) AND LEAST(deadline, browser_until, claim_until) > clock_timestamp()")
                    .bind(machine.organization_id).bind(machine.id).bind(id).execute(&mut *tx).await?.rows_affected() == 1
            }
            _ => false,
        };
        tx.commit().await?;
        if changed {
            Ok(())
        } else {
            Err(AuthError::Conflict)
        }
    }

    /// Make a freshly verified native slot selectable only in the transaction that sees its directory entry.
    pub(super) async fn confirm_published_slot(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        machine: Machine,
        owner: Uuid,
        slot: Uuid,
        provider: RuntimeLoginProvider,
    ) -> Result<bool> {
        let Some(operation) = lookup(tx, machine, slot).await? else {
            return Ok(false);
        };
        if operation.status != "publishing" || operation.provider.0 != provider {
            return Ok(false);
        }
        if !self
            .login_write_access(tx, machine, owner, &operation)
            .await?
        {
            transition(tx, machine, &operation, "cancelled").await?;
            return Ok(false);
        }
        // Local assertions and Web confirmations share this Machine's report transaction and lock.
        let active: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM machine_runtime_slots
             WHERE (organization_id, machine_id) = ($1, $2) AND unregistered_at IS NULL",
        )
        .bind(machine.organization_id)
        .bind(machine.id)
        .fetch_one(&mut **tx)
        .await?;
        if active >= 32 {
            transition(tx, machine, &operation, "failed").await?;
            return Ok(false);
        }
        if !transition(tx, machine, &operation, "succeeded").await? {
            return Ok(false);
        }
        sqlx::query("INSERT INTO machine_runtime_slots (organization_id, machine_id, slot_id, provider) VALUES ($1, $2, $3, $4)")
            .bind(machine.organization_id).bind(machine.id).bind(slot).bind(provider.key()).execute(&mut **tx).await?;
        Ok(true)
    }

    async fn login_write_access(
        &self,
        db: &mut Transaction<'_, Postgres>,
        machine: Machine,
        owner: Uuid,
        row: &LoginRow,
    ) -> Result<bool> {
        let current_session: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM bff_sessions s
            WHERE (s.id, s.account_id) = ($1, $2) AND s.revoked_at IS NULL AND s.expires_at > clock_timestamp())")
            .bind(row.session_id).bind(owner).fetch_one(&mut **db).await?;
        if !current_session {
            return Ok(false);
        }
        match self
            .authority
            .authorizer()
            .workspace(
                db,
                HumanCaller { account_id: owner },
                WorkspaceScope {
                    organization_id: machine.organization_id,
                    workspace_id: row.workspace_id,
                },
                WorkspaceAction::Write,
            )
            .await
        {
            Ok(_) => Ok(true),
            Err(crate::authority::AuthorityError::Database(error)) => Err(error.into()),
            Err(_) => Ok(false),
        }
    }
}

async fn lookup(db: &mut PgConnection, machine: Machine, id: Uuid) -> Result<Option<LoginRow>> {
    Ok(sqlx::query_as(
        "SELECT id, workspace_id, session_id, status, user_code, claim_id, to_jsonb(provider) AS provider, verification_page FROM runtime_device_logins
         WHERE (organization_id, machine_id, id) = ($1, $2, $3) FOR UPDATE",
    ).bind(machine.organization_id).bind(machine.id).bind(id).fetch_optional(db).await?)
}

async fn transition(
    db: &mut PgConnection,
    machine: Machine,
    row: &LoginRow,
    status: &str,
) -> Result<bool> {
    Ok(sqlx::query("UPDATE runtime_device_logins SET status = $4, user_code = NULL, verification_page = NULL
        WHERE (organization_id, machine_id, id) = ($1, $2, $3) AND status = $5 AND LEAST(deadline, browser_until, claim_until) > clock_timestamp()")
    .bind(machine.organization_id)
    .bind(machine.id)
    .bind(row.id)
    .bind(status)
    .bind(&row.status)
    .execute(db)
    .await?
    .rows_affected()
        == 1)
}

pub(super) async fn cancel_unsupported(
    db: &mut PgConnection,
    machine: Machine,
    providers: &[RuntimeLoginProvider],
) -> Result<()> {
    let keys: Vec<_> = providers.iter().map(|provider| provider.key()).collect();
    sqlx::query("UPDATE runtime_device_logins SET status = 'cancelled', user_code = NULL, verification_page = NULL
        WHERE (organization_id, machine_id) = ($1, $2) AND status IN ('pending', 'running', 'publishing')
        AND NOT (provider = ANY($3))")
        .bind(machine.organization_id).bind(machine.id).bind(keys).execute(db).await?;
    Ok(())
}

pub(super) async fn cancel_live(db: &mut PgConnection, machine: Machine) -> Result<()> {
    sqlx::query("UPDATE runtime_device_logins SET status = 'cancelled', user_code = NULL, verification_page = NULL
         WHERE (organization_id, machine_id) = ($1, $2) AND status IN ('pending', 'running', 'publishing')")
        .bind(machine.organization_id).bind(machine.id).execute(db).await?;
    Ok(())
}

pub(super) async fn expire(
    db: &mut PgConnection,
    machine: Machine,
    credential_version: i64,
    credential_active: bool,
) -> Result<()> {
    sqlx::query("UPDATE runtime_device_logins l SET status = 'expired', user_code = NULL, verification_page = NULL
         WHERE (l.organization_id, l.machine_id) = ($1, $2) AND status IN ('pending', 'running', 'publishing') AND (
            NOT $4 OR credential_version <> $3 OR LEAST(deadline, browser_until, claim_until) <= clock_timestamp()
            OR NOT EXISTS (SELECT 1 FROM bff_sessions s WHERE s.id = l.session_id
                AND s.revoked_at IS NULL AND s.expires_at > clock_timestamp())
            OR NOT EXISTS (SELECT 1 FROM workspace_machines b
                WHERE (b.organization_id, b.workspace_id, b.machine_id) = (l.organization_id, l.workspace_id, l.machine_id)
                    AND b.detached_at IS NULL))")
        .bind(machine.organization_id).bind(machine.id).bind(credential_version).bind(credential_active).execute(db).await?;
    Ok(())
}

fn valid_user_code(code: &str) -> bool {
    (6..=16).contains(&code.len())
        && code
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'-')
        && code.bytes().filter(u8::is_ascii_alphanumeric).count() >= 6
}
