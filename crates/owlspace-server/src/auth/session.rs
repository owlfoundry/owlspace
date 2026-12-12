use axum::http::HeaderMap;
use owlspace_types::auth::BrowserSession;
use sqlx::{PgConnection, Postgres, Transaction};
use time::OffsetDateTime;
use uuid::Uuid;

use super::{AuthError, AuthService, B64, Result, Secret, hash, matches_digest};
use crate::authority::{AuthorityError, HumanCaller, OrgAction, OrgRole, StepUp, lock_accounts};
use base64::Engine as _;

pub(super) const COOKIE: &str = "__Host-owlspace-session";
pub(super) const CSRF_HEADER: &str = "x-owlspace-csrf";

/// An admitted BFF session. Mutations must recheck it on their write transaction.
#[derive(Clone)]
pub struct VerifiedSession {
    pub(super) id: Uuid,
    account_id: Uuid,
    verifier: [u8; 32],
    pub(super) push_enrollment_generation: i64,
    csrf: String,
    pub(super) must_change_password: bool,
}

impl VerifiedSession {
    #[must_use]
    pub const fn account_id(&self) -> Uuid {
        self.account_id
    }

    pub(super) fn csrf_token(&self) -> &str {
        &self.csrf
    }

    pub(super) fn require_csrf(&self, headers: &HeaderMap) -> Result<()> {
        require_csrf(headers, &self.csrf)
    }
}

/// Fresh proof bound to one OwlSpace session and provider credential generation.
/// Construct through [`AuthService::step_up`], then recheck under the write fence.
pub struct StepUpProof {
    session: Uuid,
    password_version: Option<i64>,
    checked_at: OffsetDateTime,
}

#[derive(sqlx::FromRow)]
pub(super) struct SessionLive {
    account_id: Uuid,
    verifier: Vec<u8>,
    pub(super) push_enrollment_generation: i64,
    pub(super) password_version: Option<i64>,
    pub(super) must_change_password: bool,
    pub(super) confirmed: bool,
    pub(super) owlauth_project_id: Option<String>,
    pub(super) owlauth_app_id: Option<String>,
    pub(super) owlauth_subject: Option<Uuid>,
    pub(super) provider_session_id: Option<Uuid>,
    pub(super) provider_tokens: Option<Vec<u8>>,
    pub(super) provider_access_expires_at: Option<OffsetDateTime>,
    pub(super) refresh_claim: Option<Uuid>,
    expires_at: OffsetDateTime,
    refresh_deadline: Option<OffsetDateTime>,
}

pub(super) struct NewSession {
    pub(super) secret: Secret,
    pub(super) account_id: Uuid,
    pub(super) must_change_password: bool,
}

impl NewSession {
    pub(super) fn into_session(self) -> (Secret, BrowserSession) {
        let body = BrowserSession {
            account_id: self.account_id,
            csrf_token: csrf_token(&self.secret.entropy),
            must_change_password: self.must_change_password,
        };
        (self.secret, body)
    }
}

impl AuthService {
    pub(super) async fn authenticate(&self, headers: &HeaderMap) -> Result<VerifiedSession> {
        self.authenticate_on(&mut *self.pool.acquire().await?, headers)
            .await
    }

    pub(super) async fn authenticate_on(
        &self,
        db: &mut PgConnection,
        headers: &HeaderMap,
    ) -> Result<VerifiedSession> {
        let secret = Secret::parse(cookie(headers, COOKIE).ok_or(AuthError::Unauthorized)?, "")?;
        let row = self.session_row(db, secret.id).await?;
        let verifier = secret.verifier();
        if !matches_digest(&row.verifier, &verifier) {
            return Err(AuthError::Unauthorized);
        }
        Ok(VerifiedSession {
            id: secret.id,
            account_id: row.account_id,
            verifier,
            push_enrollment_generation: row.push_enrollment_generation,
            csrf: csrf_token(&secret.entropy),
            must_change_password: row.must_change_password,
        })
    }

    pub(crate) async fn check_carrier_session(
        &self,
        db: &mut PgConnection,
        session: Uuid,
        account: Uuid,
    ) -> Result<OffsetDateTime> {
        let row = self.session_row(db, session).await?;
        if row.account_id != account || row.must_change_password {
            return Err(AuthError::Unauthorized);
        }
        Ok(row
            .expires_at
            .min(row.refresh_deadline.unwrap_or(row.expires_at)))
    }

    async fn session_row(&self, db: &mut PgConnection, id: Uuid) -> Result<SessionLive> {
        let row: SessionLive = sqlx::query_as("SELECT s.account_id, s.verifier, s.password_version, s.push_enrollment_generation,
            coalesce(c.must_change_password AND s.password_version IS NOT NULL, false) AS must_change_password,
            coalesce(s.password_confirmed_at > clock_timestamp() - interval '10 minutes', false) AS confirmed,
            s.owlauth_project_id, s.owlauth_app_id, s.owlauth_subject, s.provider_session_id, s.provider_tokens,
            s.provider_access_expires_at, s.refresh_claim, s.expires_at, s.refresh_deadline
            FROM bff_sessions s JOIN accounts a ON a.id = s.account_id AND a.status = 'active'
            LEFT JOIN local_credentials c ON c.account_id = s.account_id
            WHERE s.id = $1 AND s.revoked_at IS NULL AND s.expires_at > clock_timestamp()
            AND (s.refresh_deadline IS NULL OR s.refresh_deadline > clock_timestamp())
            AND (s.password_version IS NULL OR s.password_version = c.password_version)")
            .bind(id).fetch_optional(db).await?.ok_or(AuthError::Unauthorized)?;
        if row.password_version.is_some() {
            if !self.local_enabled {
                return Err(AuthError::Unauthorized);
            }
        } else if !self
            .owlauth
            .as_ref()
            .is_some_and(|provider| provider.matches_session(&row))
        {
            return Err(AuthError::Unauthorized);
        }
        Ok(row)
    }

    pub(super) async fn check_session(
        &self,
        db: &mut PgConnection,
        session: &VerifiedSession,
        allow_password_change: bool,
    ) -> Result<SessionLive> {
        let row = self.session_row(db, session.id).await?;
        if row.account_id != session.account_id || !matches_digest(&row.verifier, &session.verifier)
        {
            return Err(AuthError::Unauthorized);
        }
        if row.must_change_password && !allow_password_change {
            return Err(AuthError::PasswordChangeRequired);
        }
        Ok(row)
    }

    /// Verify a recent local password confirmation or perform live OwlAuth introspection.
    /// Run outside the action transaction; the result is session-bound and short-lived.
    /// # Errors
    /// Rejects stale or invalid credentials, missing step-up, and unavailable dependencies.
    pub async fn step_up(&self, session: &VerifiedSession) -> Result<StepUpProof> {
        let row = self
            .check_session(&mut *self.pool.acquire().await?, session, false)
            .await?;
        if row.password_version.is_some() {
            if !row.confirmed {
                return Err(AuthorityError::StepUpRequired.into());
            }
        } else {
            self.introspect(session, row).await?;
            return Ok(StepUpProof {
                session: session.id,
                password_version: None,
                checked_at: OffsetDateTime::now_utc(),
            });
        }
        Ok(StepUpProof {
            session: session.id,
            password_version: row.password_version,
            checked_at: OffsetDateTime::now_utc(),
        })
    }

    /// Lock and recheck a real BFF session in the transaction that will perform the action.
    /// The result is for the Core Authorizer; resolve the action's scope on this same transaction.
    /// # Errors
    /// Rejects revoked sessions, password changes and stale or mismatched step-up.
    pub async fn fence_session(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        session: &VerifiedSession,
        proof: Option<&StepUpProof>,
    ) -> Result<HumanCaller> {
        lock_accounts(tx, &[session.account_id]).await?;
        self.recheck_caller(tx, session, proof).await
    }

    pub(crate) async fn recheck_caller(
        &self,
        db: &mut PgConnection,
        session: &VerifiedSession,
        proof: Option<&StepUpProof>,
    ) -> Result<HumanCaller> {
        let row = self.check_session(db, session, false).await?;
        let step_up = if let Some(proof) = proof {
            if proof.session != session.id
                || proof.password_version != row.password_version
                || (proof.checked_at - OffsetDateTime::now_utc())
                    .abs()
                    .whole_seconds()
                    >= 30
                || (row.password_version.is_some() && !row.confirmed)
            {
                return Err(AuthorityError::StepUpRequired.into());
            }
            StepUp::Fresh
        } else {
            StepUp::Absent
        };
        Ok(HumanCaller {
            account_id: session.account_id,
            step_up,
        })
    }

    /// Fence the session and require a minimum current Organization role.
    /// # Errors
    /// Rejects invalid session/step-up or insufficient access to the selected Organization.
    pub async fn fence_organization(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        session: &VerifiedSession,
        proof: Option<&StepUpProof>,
        organization_id: Uuid,
        minimum: OrgRole,
    ) -> Result<HumanCaller> {
        lock_accounts(tx, &[session.account_id]).await?;
        self.authority.lock_org(tx, organization_id).await?;
        let caller = self.recheck_caller(tx, session, proof).await?;
        let authority = self
            .authority
            .authorizer()
            .organization(tx, caller, organization_id, OrgAction::Discover)
            .await?;
        if authority.organization_role < minimum {
            return Err(AuthorityError::Denied.into());
        }
        Ok(caller)
    }

    pub(super) async fn replaced_session(
        &self,
        headers: &HeaderMap,
    ) -> Result<Option<PriorSession>> {
        match self.authenticate(headers).await {
            Ok(prior) => Ok(Some((prior.account_id, prior.id))),
            Err(AuthError::Unauthorized) => Ok(None),
            Err(error) => Err(error),
        }
    }

    pub(super) async fn logout(&self, session: &VerifiedSession) -> Result<()> {
        let mut tx = self.begin().await?;
        lock_accounts(&mut tx, &[session.account_id]).await?;
        self.check_session(&mut tx, session, true).await?;
        let changes = revoke_sessions(&mut tx, session.account_id, Some(session.id)).await?;
        changes.commit(tx).await?;
        Ok(())
    }
}

pub(super) type PriorSession = (Uuid, Uuid);

/// Stop reminders bound to a replaced cookie and fence PUTs admitted under its old generation.
/// The sign-in transaction holds the prior account lock; the old session stays valid elsewhere.
pub(super) async fn clear_replaced_push(
    db: &mut PgConnection,
    prior: Option<PriorSession>,
) -> Result<()> {
    if let Some((account, session)) = prior {
        sqlx::query(
            "UPDATE bff_sessions SET push_enrollment_generation = push_enrollment_generation + 1
             WHERE (account_id, id) = ($1, $2)",
        )
        .bind(account)
        .bind(session)
        .execute(&mut *db)
        .await?;
        crate::notifications::push::remove_session(db, account, Some(session)).await?;
    }
    Ok(())
}

pub(super) async fn revoke_sessions(
    db: &mut PgConnection,
    account: Uuid,
    session: Option<Uuid>,
) -> Result<crate::presence::Changes> {
    let changes = crate::carriers::kick_browser(db, account, session, None, None).await?;
    sqlx::query("UPDATE bff_sessions SET revoked_at = clock_timestamp(), provider_tokens = NULL,
        provider_access_expires_at = NULL, refresh_claim = NULL, refresh_deadline = NULL WHERE account_id = $1 AND revoked_at IS NULL
        AND ($2::uuid IS NULL OR id = $2)")
        .bind(account).bind(session).execute(&mut *db).await?;
    crate::notifications::push::remove_session(db, account, session).await?;
    Ok(changes)
}

// The caller holds the account lock across credential revocation and carrier kick marking.
pub(super) async fn disable_account(
    db: &mut PgConnection,
    account: Uuid,
) -> Result<crate::presence::Changes> {
    sqlx::query("UPDATE accounts SET status = 'disabled' WHERE id = $1")
        .bind(account)
        .execute(&mut *db)
        .await?;
    let changes = revoke_sessions(db, account, None).await?;
    crate::carriers::kick_owned_machines(db, account, None).await?;
    sqlx::query("UPDATE personal_access_tokens SET revoked_at = clock_timestamp() WHERE account_id = $1 AND revoked_at IS NULL")
        .bind(account).execute(&mut *db).await?;
    sqlx::query("UPDATE pat_exchange_codes SET revoked_at = clock_timestamp() WHERE account_id = $1 AND revoked_at IS NULL AND consumed_at IS NULL")
        .bind(account).execute(&mut *db).await?;
    sqlx::query("UPDATE oauth_grants SET revoked_at = clock_timestamp() WHERE account_id = $1 AND revoked_at IS NULL")
        .bind(account).execute(db).await?;
    Ok(changes)
}

pub(super) fn cookie<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    let mut found = None;
    for value in headers.get_all(axum::http::header::COOKIE) {
        for (key, value) in value
            .to_str()
            .ok()?
            .split(';')
            .filter_map(|pair| pair.trim().split_once('='))
        {
            if key == name && found.replace(value).is_some() {
                return None;
            }
        }
    }
    found
}

pub(super) fn csrf_token(entropy: &[u8]) -> String {
    let mut input = b"owlspace-csrf-v1:".to_vec();
    input.extend_from_slice(entropy);
    B64.encode(hash(&input))
}

pub(super) fn require_csrf(headers: &HeaderMap, expected: &str) -> Result<()> {
    let mut headers = headers.get_all(CSRF_HEADER).iter();
    if headers
        .next()
        .is_some_and(|header| matches_digest(header.as_bytes(), expected.as_bytes()))
        && headers.next().is_none()
    {
        Ok(())
    } else {
        Err(AuthError::BrowserProof)
    }
}
