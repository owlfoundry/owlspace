use std::time::Duration;

use tokio::time::Instant;

use axum::http::HeaderMap;
use owlspace_types::auth::BrowserSession;
use sqlx::{PgConnection, Postgres, Transaction};
use time::OffsetDateTime;
use uuid::Uuid;

use super::{AuthError, AuthService, B64, Result, Secret, hash, matches_digest};
use crate::{
    authority::{
        AuthorityError, AuthorizedHuman, HumanCaller, OrgAction, OrgRole, WorkspaceAction,
        WorkspaceScope, lock_accounts, lock_workspace,
    },
    jobs::record_committed_wake,
};
use base64::Engine as _;

pub(super) const COOKIE: &str = "__Host-owlspace-session";
pub(super) const SESSION_BINDING_COOKIE: &str = "__Host-owlspace-session-binding";
pub(super) const CSRF_HEADER: &str = "x-owlspace-csrf";

/// Authentication method that established a Browser session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SessionAuthMethod {
    Password,
    OwlAuth,
}

/// In-process HTTP response extension describing a change to the Browser session cookie.
/// It contains presentation/analytics facts, not a credential or proof of live authority.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BrowserSessionCookie {
    Issued {
        account_id: Uuid,
        max_age_secs: u32,
        method: SessionAuthMethod,
    },
    Renewed {
        account_id: Uuid,
        max_age_secs: u32,
    },
    Cleared,
}

#[derive(Clone, Copy)]
enum IdleRenewalSource {
    Fixed,
    Local,
    OwlAuth,
}

#[derive(Default)]
pub(super) struct IdleRenewal {
    pub(super) cookie_expires_at: Option<OffsetDateTime>,
    pub(super) retry_after_ms: Option<u32>,
}

/// An admitted BFF session. Mutations must recheck it on their write transaction.
#[derive(Clone)]
pub struct VerifiedSession {
    pub(super) id: Uuid,
    account_id: Uuid,
    verifier: [u8; 32],
    pub(super) provider_verified_until: Option<Instant>,
    pub(super) push_enrollment_generation: i64,
    csrf: String,
    pub(super) must_change_password: bool,
    idle_renewal: IdleRenewalSource,
}

impl VerifiedSession {
    #[must_use]
    pub const fn account_id(&self) -> Uuid {
        self.account_id
    }

    pub(crate) const fn session_id(&self) -> Uuid {
        self.id
    }

    pub(super) fn idle_renewal_available(&self) -> bool {
        !matches!(self.idle_renewal, IdleRenewalSource::Fixed)
    }

    pub(super) fn csrf_token(&self) -> &str {
        &self.csrf
    }

    pub(super) fn capability_caller(&self) -> crate::BrowserCapabilityCaller {
        crate::BrowserCapabilityCaller {
            account_id: self.account_id,
            must_change_password: self.must_change_password,
        }
    }

    pub(super) fn require_csrf(&self, headers: &HeaderMap) -> Result<()> {
        require_csrf(headers, &self.csrf)
    }
}

#[derive(sqlx::FromRow)]
pub(super) struct SessionLive {
    account_id: Uuid,
    pub(super) email: Option<String>,
    pub(super) display_name: String,
    pub(super) avatar_sha256: Option<Vec<u8>>,
    verifier: Vec<u8>,
    pub(super) push_enrollment_generation: i64,
    pub(super) password_version: Option<i64>,
    pub(super) must_change_password: bool,
    pub(super) owlauth_project_id: Option<String>,
    pub(super) owlauth_app_id: Option<String>,
    pub(super) owlauth_subject: Option<Uuid>,
    pub(super) provider_session_id: Option<Uuid>,
    pub(super) provider_tokens: Option<Vec<u8>>,
    pub(super) provider_access_expires_at: Option<OffsetDateTime>,
    pub(super) refresh_claim: Option<Uuid>,
    pub(super) expires_at: OffsetDateTime,
    pub(super) refresh_deadline: Option<OffsetDateTime>,
    pub(super) provider_renew_after: Option<OffsetDateTime>,
    pub(super) provider_rotation_backoff_until: Option<OffsetDateTime>,
    pub(super) observed_at: OffsetDateTime,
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
    pub(crate) async fn authenticate(&self, headers: &HeaderMap) -> Result<VerifiedSession> {
        self.authenticate_on(&mut *self.state.pool.acquire().await?, headers)
            .await
    }

    pub(super) async fn authenticate_on(
        &self,
        db: &mut PgConnection,
        headers: &HeaderMap,
    ) -> Result<VerifiedSession> {
        self.authenticate_with_row(db, headers)
            .await
            .map(|(session, _)| session)
    }

    pub(super) async fn authenticate_with_row(
        &self,
        db: &mut PgConnection,
        headers: &HeaderMap,
    ) -> Result<(VerifiedSession, SessionLive)> {
        let secret = Secret::parse(cookie(headers, COOKIE).ok_or(AuthError::Unauthorized)?, "")?;
        // Active sessions can outlive the 14-day replacement-login guard. Renewal
        // must not reissue the binding, because a delayed renewal could replace it.
        if let Some(binding) = unique_cookie(headers, SESSION_BINDING_COOKIE)?
            && binding
                != secret
                    .id
                    .as_hyphenated()
                    .encode_lower(&mut Uuid::encode_buffer())
        {
            return Err(AuthError::Unauthorized);
        }
        let row = self.session_row(db, secret.id).await?;
        let verifier = secret.verifier();
        if !matches_digest(&row.verifier, &verifier) {
            return Err(AuthError::Unauthorized);
        }
        let session = VerifiedSession {
            provider_verified_until: None,
            id: secret.id,
            account_id: row.account_id,
            verifier,
            push_enrollment_generation: row.push_enrollment_generation,
            csrf: csrf_token(&secret.entropy),
            must_change_password: row.must_change_password,
            idle_renewal: if row.provider_renew_after.is_some() {
                IdleRenewalSource::OwlAuth
            } else if self.state.local_password.renewable()
                && row.password_version.is_some()
                && !row.must_change_password
            {
                IdleRenewalSource::Local
            } else {
                IdleRenewalSource::Fixed
            },
        };
        Ok((session, row))
    }

    pub(crate) async fn capability_caller(
        &self,
        db: &mut PgConnection,
        headers: &HeaderMap,
    ) -> Option<crate::BrowserCapabilityCaller> {
        self.authenticate_on(db, headers)
            .await
            .ok()
            .map(|session| session.capability_caller())
    }

    /// Check current Workspace Write eligibility on the supplied read-only snapshot.
    /// Use [`Self::fence_workspace_write`] for mutations.
    ///
    /// # Errors
    /// Rejects stale sessions or insufficient Workspace authority.
    pub async fn browser_workspace_write_eligibility(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        session: &VerifiedSession,
        scope: WorkspaceScope,
    ) -> Result<AuthorizedHuman> {
        let caller = self.recheck_caller(tx, session).await?;
        Ok(self
            .authority
            .authorizer()
            .workspace(tx, caller, scope, WorkspaceAction::Write)
            .await?)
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
        let row: SessionLive = sqlx::query_as("SELECT s.account_id, a.email, a.display_name, a.avatar_sha256, s.verifier, s.password_version, s.push_enrollment_generation,
            coalesce(c.must_change_password AND s.password_version IS NOT NULL, false) AS must_change_password,
            s.owlauth_project_id, s.owlauth_app_id, s.owlauth_subject, s.provider_session_id, s.provider_tokens,
            s.provider_access_expires_at, s.refresh_claim, s.expires_at, s.refresh_deadline,
            s.provider_renew_after, s.provider_rotation_backoff_until, clock_timestamp() AS observed_at
            FROM bff_sessions s JOIN accounts a ON a.id = s.account_id AND a.status = 'active'
            LEFT JOIN local_credentials c ON c.account_id = s.account_id
            WHERE s.id = $1 AND s.revoked_at IS NULL AND s.expires_at > clock_timestamp()
            AND (s.refresh_deadline IS NULL OR s.refresh_deadline > clock_timestamp())
            AND (s.password_version IS NULL OR s.password_version = c.password_version)")
            .bind(id).fetch_optional(db).await?.ok_or(AuthError::Unauthorized)?;
        if row.password_version.is_some() {
            if !self.state.local_password.enabled() {
                return Err(AuthError::Unauthorized);
            }
        } else if !self
            .state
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

    /// Recheck push enrollment after the caller has locked the affected accounts.
    pub(crate) async fn recheck_push_enrollment(
        &self,
        db: &mut PgConnection,
        session: &VerifiedSession,
    ) -> Result<()> {
        let live = self.check_session(db, session, false).await?;
        if live.push_enrollment_generation != session.push_enrollment_generation {
            return Err(AuthError::Conflict);
        }
        Ok(())
    }

    /// Check that OwlAuth still accepts the upstream session before a sensitive BFF write.
    /// An extension mutation obtains `session` through [`super::BrowserMutation`] for
    /// Origin and CSRF admission. Run this check before starting the write transaction:
    /// it can refresh the access token and contact OwlAuth. Pass the returned session
    /// to [`Self::fence_session`] in the write transaction to recheck local validity and
    /// the short-lived provider proof. A local session needs only the transaction fence.
    ///
    /// # Errors
    /// Rejects an invalid session or an inactive or unavailable provider session.
    pub async fn verify_provider_session(
        &self,
        mut session: VerifiedSession,
    ) -> Result<VerifiedSession> {
        if self.state.owlauth.is_some() {
            let row = self
                .check_session(&mut *self.state.pool.acquire().await?, &session, false)
                .await?;
            if row.password_version.is_none() {
                self.introspect(&session, row).await?;
                session.provider_verified_until = Some(Instant::now() + Duration::from_secs(30));
            }
        }
        Ok(session)
    }

    /// Lock and recheck a real BFF session in the transaction that will perform the action.
    /// The result is for the Core Authorizer; resolve the action's scope on this same transaction.
    /// # Errors
    /// Rejects revoked sessions, password changes.
    pub async fn fence_session(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        session: &VerifiedSession,
    ) -> Result<HumanCaller> {
        lock_accounts(tx, &[session.account_id]).await?;
        self.recheck_caller(tx, session).await
    }

    /// Fence an extension write that depends on Workspace file reads.
    /// Validate the browser mutation proof and call [`Self::verify_provider_session`]
    /// before opening the write transaction.
    ///
    /// # Errors
    /// Rejects stale sessions, insufficient Workspace authority, and stopped Organizations.
    pub async fn fence_workspace_write(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        session: &VerifiedSession,
        scope: WorkspaceScope,
    ) -> Result<AuthorizedHuman> {
        lock_accounts(tx, &[session.account_id]).await?;
        self.authority
            .lock_org_exclusive(tx, scope.organization_id)
            .await?;
        let write_access = self
            .authority
            .check_write_access(tx, scope.organization_id)
            .await;
        let locked = lock_workspace(tx, scope).await;
        let caller = self.workspace_write_session(tx, session).await?;
        let admission = self
            .authority
            .authorizer()
            .workspace_admission(tx, caller, scope)
            .await?;
        let writer = admission.authorize(caller.account_id, WorkspaceAction::Write)?;
        admission.authorize(caller.account_id, WorkspaceAction::FileRead)?;
        locked?;
        write_access?;
        Ok(writer)
    }

    // Validate the Browser session and provider proof after the caller's account and
    // Workspace write fences are held.
    pub(crate) async fn workspace_write_session(
        &self,
        db: &mut PgConnection,
        session: &VerifiedSession,
    ) -> Result<HumanCaller> {
        let row = self.check_session(db, session, false).await?;
        if row.password_version.is_none()
            && session
                .provider_verified_until
                .is_none_or(|until| Instant::now() >= until)
        {
            return Err(AuthError::ProviderUnavailable);
        }
        Ok(HumanCaller {
            account_id: row.account_id,
        })
    }

    pub(crate) async fn recheck_caller(
        &self,
        db: &mut PgConnection,
        session: &VerifiedSession,
    ) -> Result<HumanCaller> {
        self.check_session(db, session, false).await?;
        if session
            .provider_verified_until
            .is_some_and(|until| Instant::now() >= until)
        {
            return Err(AuthError::ProviderUnavailable);
        }
        Ok(HumanCaller {
            account_id: session.account_id,
        })
    }

    /// Fence the session and require a minimum current Organization role.
    /// # Errors
    /// Rejects invalid session or insufficient access to the selected Organization.
    pub async fn fence_organization(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        session: &VerifiedSession,
        organization_id: Uuid,
        minimum: OrgRole,
    ) -> Result<HumanCaller> {
        // This entry point admits Organization-wide mutations. Context writers choose
        // their tier's fence after fencing the session, before any Workspace write.
        lock_accounts(tx, &[session.account_id]).await?;
        self.authority
            .lock_org_exclusive(tx, organization_id)
            .await?;
        let caller = self.recheck_caller(tx, session).await?;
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

    pub(super) async fn renew_idle_session(
        &self,
        session: &VerifiedSession,
    ) -> Result<IdleRenewal> {
        if matches!(session.idle_renewal, IdleRenewalSource::OwlAuth) {
            return self.renew_owlauth_session(session).await;
        }
        let mut tx = self.begin().await?;
        lock_accounts(&mut tx, &[session.account_id]).await?;
        let row = self.check_session(&mut tx, session, false).await?;
        let Some(version) = row
            .password_version
            .filter(|_| self.state.local_password.renewable())
        else {
            return Ok(IdleRenewal::default());
        };
        let expires_at = sqlx::query_scalar(
            "UPDATE bff_sessions SET expires_at = clock_timestamp() + interval '168 hours'
             WHERE (account_id, id, password_version) = ($1, $2, $3)
               AND revoked_at IS NULL AND expires_at > clock_timestamp()
               AND refresh_claim IS NULL AND refresh_deadline IS NULL
             RETURNING expires_at",
        )
        .bind(session.account_id)
        .bind(session.id)
        .bind(version)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(AuthError::Unauthorized)?;
        // Extend only carriers still governed by the prior BFF deadline. Independent caps
        // (including pending admission), elapsed deadlines and existing kicks stay in force.
        let updated = sqlx::query(
            "UPDATE ws_connections SET authority_expires_at = $4
             WHERE (account_id, bff_session_id) = ($1, $2)
               AND authority_expires_at = $3 AND authority_expires_at > clock_timestamp()
               AND kick_requested_at IS NULL
               AND (state <> 'pending' OR pending_expires_at > clock_timestamp())",
        )
        .bind(session.account_id)
        .bind(session.id)
        .bind(row.expires_at)
        .bind(expires_at)
        .execute(&mut *tx)
        .await?
        .rows_affected();
        tx.commit().await?;
        if updated != 0 {
            record_committed_wake(expires_at);
        }
        Ok(IdleRenewal {
            cookie_expires_at: Some(expires_at),
            retry_after_ms: None,
        })
    }

    pub(super) async fn logout(&self, session: &VerifiedSession) -> Result<()> {
        let mut tx = self.begin().await?;
        lock_accounts(&mut tx, &[session.account_id]).await?;
        let row = self.check_session(&mut tx, session, true).await?;
        let changes = revoke_sessions(&mut tx, session.account_id, Some(session.id)).await?;
        changes.commit(tx).await?;
        self.logout_provider_session(session, row).await;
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
    revoke_session_records(db, account, session).await?;
    Ok(changes)
}

pub(super) async fn revoke_session_records(
    db: &mut PgConnection,
    account: Uuid,
    session: Option<Uuid>,
) -> Result<u64> {
    let revoked = sqlx::query(
        "UPDATE bff_sessions SET revoked_at = clock_timestamp(), provider_tokens = NULL,
        provider_access_expires_at = NULL, provider_renew_after = NULL,
        provider_rotation_backoff_until = NULL, refresh_claim = NULL, refresh_deadline = NULL
        WHERE account_id = $1 AND revoked_at IS NULL
        AND ($2::uuid IS NULL OR id = $2)",
    )
    .bind(account)
    .bind(session)
    .execute(&mut *db)
    .await?;
    crate::notifications::push::remove_session(db, account, session).await?;
    Ok(revoked.rows_affected())
}

pub(super) fn cookie<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    unique_cookie(headers, name).ok().flatten()
}

fn unique_cookie<'a>(headers: &'a HeaderMap, name: &str) -> Result<Option<&'a str>> {
    let mut found = None;
    for value in headers.get_all(axum::http::header::COOKIE) {
        for pair in value
            .to_str()
            .map_err(|_| AuthError::Unauthorized)?
            .split(';')
        {
            let pair = pair.trim();
            match pair.split_once('=') {
                Some((key, value)) if key.trim() == name => {
                    if key != name || found.replace(value).is_some() {
                        return Err(AuthError::Unauthorized);
                    }
                }
                None if pair == name => return Err(AuthError::Unauthorized),
                _ => {}
            }
        }
    }
    Ok(found)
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
