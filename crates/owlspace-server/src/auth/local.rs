use argon2::{Argon2, PasswordHash, PasswordHasher, PasswordVerifier, RECOMMENDED_SALT_LEN};
use owlspace_types::auth::{LocalRegistration, PasswordChange, PasswordLogin, PasswordResetIssued};
use sqlx::{PgConnection, Postgres, Transaction};
use time::OffsetDateTime;
use uuid::Uuid;

use super::{
    AuthError, AuthService, BOOTSTRAP_LOCK, Result, Secret, advisory, matches_digest, random,
    session::{
        DisableSource, NewSession, PriorSession, VerifiedSession, clear_replaced_push,
        disable_account, revoke_sessions,
    },
};
use crate::{
    authority::{
        Authority, AuthorityError, HumanCaller, InviteScope, OrgAction, OrgRole,
        ensure_other_org_owner, lock_accounts, org_role,
    },
    config::{ConfigError, ServerConfig},
    jobs::record_committed_wake,
};

const RESET_PREFIX: &str = "owls_reset_";

pub(crate) fn is_password_reset_token(token: &str) -> bool {
    Secret::parse(token, RESET_PREFIX).is_ok()
}
const DUMMY_HASH: &str =
    "$argon2id$v=19$m=19456,t=2,p=1$c29tZXNhbHQ$AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";

#[derive(sqlx::FromRow)]
struct Credential {
    account_id: Uuid,
    password_hash: String,
    password_version: i64,
    must_change_password: bool,
}

impl AuthService {
    fn require_local(&self) -> Result<()> {
        if self.local_password.enabled() {
            Ok(())
        } else {
            Err(AuthError::NotFound)
        }
    }

    pub(super) async fn setup_pending(&self) -> Result<bool> {
        self.require_local()?;
        Ok(
            sqlx::query_scalar("SELECT NOT EXISTS (SELECT 1 FROM accounts)")
                .fetch_one(&self.pool)
                .await?,
        )
    }

    pub(crate) async fn bootstrap_env(&self, config: &ServerConfig) -> Result<()> {
        if !self.local_password.enabled() || !self.setup_pending().await? {
            return Ok(());
        }
        let (email, password) = match (&config.bootstrap_admin_email, &config.bootstrap_admin_password) {
            (None, None) => return Ok(()),
            (Some(email), Some(password)) => (email, password.resolve("OWLSPACE_BOOTSTRAP_ADMIN_PASSWORD")?),
            _ => return Err(ConfigError::Auth("first boot requires both OWLSPACE_BOOTSTRAP_ADMIN_EMAIL and OWLSPACE_BOOTSTRAP_ADMIN_PASSWORD (or its file)").into()),
        };
        match self
            .bootstrap(LocalRegistration {
                email: email.clone(),
                display_name: "Administrator".into(),
                password: password.expose().to_owned(),
            })
            .await
        {
            Ok(_) | Err(AuthError::NotFound) => Ok(()),
            Err(error) => Err(error),
        }
    }

    pub(super) async fn bootstrap(&self, input: LocalRegistration) -> Result<Uuid> {
        if !self.setup_pending().await? {
            return Err(AuthError::NotFound);
        }
        let email = normalize_email(&input.email)?;
        let password = self.hash_password(input.password).await?;
        let mut tx = self.begin().await?;
        advisory(&mut tx, BOOTSTRAP_LOCK).await?;
        let pending: bool = sqlx::query_scalar("SELECT NOT EXISTS (SELECT 1 FROM accounts)")
            .fetch_one(&mut *tx)
            .await?;
        if !pending {
            return Err(AuthError::NotFound);
        }
        let account = register(&mut tx, &email, &input.display_name, &password, false).await?;
        let org = match self
            .authority
            .bootstrap_single(&mut tx, account, "OwlSpace")
            .await
        {
            Ok(org) => org,
            Err(error) => return Err(self.rollback_authority_error(tx, None, error.into()).await),
        };
        tx.commit().await?;
        self.publish_organization_created(org).await;
        Ok(account)
    }

    pub(super) async fn login(
        &self,
        input: PasswordLogin,
        prior: Option<PriorSession>,
    ) -> Result<NewSession> {
        self.require_local()?;
        let email = normalize_email(&input.email).map_err(|_| AuthError::Unauthorized)?;
        let credential: Option<Credential> = sqlx::query_as("SELECT account_id, password_hash, password_version, must_change_password FROM local_credentials WHERE email = $1")
            .bind(&email).fetch_optional(&self.pool).await?;
        let hash = credential
            .as_ref()
            .map_or(DUMMY_HASH, |row| row.password_hash.as_str());
        let verified = self
            .verify_password(input.password, hash.to_owned())
            .await?;
        let credential = credential
            .filter(|_| verified)
            .ok_or(AuthError::Unauthorized)?;
        let mut tx = self.begin().await?;
        let account = credential.account_id;
        lock_accounts(&mut tx, &[account, prior.map_or(account, |(id, _)| id)]).await?;
        let live: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM accounts a JOIN local_credentials c ON c.account_id = a.id
            WHERE a.id = $1 AND a.status = 'active' AND c.password_version = $2)")
            .bind(credential.account_id).bind(credential.password_version).fetch_one(&mut *tx).await?;
        if !live {
            return Err(AuthError::Unauthorized);
        }
        let session = insert_session(
            &mut tx,
            credential.account_id,
            credential.password_version,
            credential.must_change_password,
        )
        .await?;
        clear_replaced_push(&mut tx, prior).await?;
        tx.commit().await?;
        Ok(session)
    }

    pub(super) async fn signup(
        &self,
        input: LocalRegistration,
        invite: Option<&str>,
        prior: Option<PriorSession>,
    ) -> Result<NewSession> {
        self.require_local()?;
        if invite.is_none() && !self.signup_enabled {
            return Err(AuthError::NotFound);
        }
        let email = normalize_email(&input.email)?;
        let password = self.hash_password(input.password).await?;
        let mut tx = self.begin().await?;
        let org = self
            .authority
            .fixed_organization(&mut tx)
            .await?
            .ok_or(AuthError::NotFound)?;
        if let Some((prior_account, _)) = prior {
            // The account created below is private to this transaction.
            lock_accounts(&mut tx, &[prior_account]).await?;
        }
        let account = register(&mut tx, &email, &input.display_name, &password, false).await?;
        let admission = if let Some(token) = invite {
            self.authority
                .redeem_invite(
                    &mut tx,
                    HumanCaller {
                        account_id: account,
                    },
                    token,
                )
                .await
                .map(|result| result.added_billable_seat)
        } else {
            self.authority
                .admit_local_member(&mut tx, org.organization_id, account)
                .await
                .map(|()| true)
        };
        let added_billable_seat = match admission {
            Ok(added) => added,
            Err(error) => return Err(self.rollback_authority_error(tx, None, error.into()).await),
        };
        let session = insert_session(&mut tx, account, 1, false).await?;
        clear_replaced_push(&mut tx, prior).await?;
        tx.commit().await?;
        if added_billable_seat {
            self.publish_seat_added(org.organization_id).await;
        }
        Ok(session)
    }

    pub(super) async fn accept_invite(&self, session: &VerifiedSession, token: &str) -> Result<()> {
        self.limiter
            .check("invite-accept", session.account_id(), 10)?;
        let mut tx = self.begin().await?;
        let caller = self.fence_session(&mut tx, session).await?;
        let (result, changes) = match self
            .authority
            .redeem_invite_with_presence(&mut tx, caller, token)
            .await
        {
            Ok(result) => result,
            Err(error) => return Err(self.rollback_authority_error(tx, None, error.into()).await),
        };
        changes.commit(tx).await?;
        if result.added_billable_seat {
            self.publish_seat_added(match result.scope {
                InviteScope::Workspace(scope) => scope.organization_id,
                InviteScope::Organization(org) => org,
            })
            .await;
        }
        if result.applied && matches!(result.scope, InviteScope::Workspace(_)) {
            record_committed_wake(OffsetDateTime::now_utc());
        }
        Ok(())
    }

    pub(super) async fn owner_add_account(
        &self,
        session: &VerifiedSession,
        input: LocalRegistration,
    ) -> Result<Uuid> {
        self.limiter
            .check("account-create", session.account_id(), 10)?;
        self.require_local()?;
        // Take the expensive password hash only after an initial owner check.
        let mut tx = self.begin().await?;
        let org = self
            .authority
            .fixed_organization(&mut tx)
            .await?
            .ok_or(AuthError::NotFound)?
            .organization_id;
        let caller = self.recheck_caller(&mut tx, session).await?;
        self.require_owner(&mut tx, caller, org).await?;
        tx.rollback().await?;
        let email = normalize_email(&input.email)?;
        let password = self.hash_password(input.password).await?;
        let mut tx = self.begin().await?;
        let account = register(&mut tx, &email, &input.display_name, &password, true).await?;
        lock_accounts(&mut tx, &[session.account_id(), account]).await?;
        self.authority.lock_org_exclusive(&mut tx, org).await?;
        let caller = self.recheck_caller(&mut tx, session).await?;
        self.require_owner(&mut tx, caller, org).await?;
        if let Err(error) = self
            .authority
            .admit_local_member(&mut tx, org, account)
            .await
        {
            return Err(self.rollback_authority_error(tx, None, error.into()).await);
        }
        tx.commit().await?;
        self.publish_seat_added(org).await;
        Ok(account)
    }

    async fn require_owner(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        caller: HumanCaller,
        org: Uuid,
    ) -> Result<()> {
        let authorized = self
            .authority
            .authorizer()
            .organization(tx, caller, org, OrgAction::Discover)
            .await?;
        if authorized.organization_role != OrgRole::Owner {
            return Err(AuthorityError::Denied.into());
        }
        Ok(())
    }

    pub(super) async fn change_password(
        &self,
        session: &VerifiedSession,
        input: PasswordChange,
    ) -> Result<()> {
        self.limiter
            .check("password-change", session.account_id(), 10)?;
        let version = self
            .verify_current_password(session, input.current_password)
            .await?;
        let replacement = self.hash_password(input.new_password).await?;
        let mut tx = self.begin().await?;
        lock_accounts(&mut tx, &[session.account_id()]).await?;
        if self
            .check_session(&mut tx, session, true)
            .await?
            .password_version
            != Some(version)
        {
            return Err(AuthError::Unauthorized);
        }
        let changes =
            replace_password(&mut tx, session.account_id(), version, &replacement).await?;
        changes.commit(tx).await?;
        Ok(())
    }

    async fn verify_current_password(
        &self,
        session: &VerifiedSession,
        password: String,
    ) -> Result<i64> {
        self.limiter
            .check("password-verify", session.account_id(), 10)?;
        self.require_local()?;
        let (hash, version): (String, i64) = sqlx::query_as(
            "SELECT password_hash, password_version FROM local_credentials WHERE account_id = $1",
        )
        .bind(session.account_id())
        .fetch_optional(&self.pool)
        .await?
        .ok_or(AuthError::Unauthorized)?;
        if !self.verify_password(password, hash).await? {
            return Err(AuthError::Unauthorized);
        }
        Ok(version)
    }

    pub(super) async fn issue_reset(
        &self,
        session: &VerifiedSession,
        account: Uuid,
    ) -> Result<PasswordResetIssued> {
        self.limiter
            .check("reset-issue", session.account_id(), 10)?;
        self.require_local()?;
        let session = &self.verify_provider_session(session.clone()).await?;
        let mut tx = self.begin().await?;
        let org = self.lock_owner_action(&mut tx, session, account).await?;
        let version: i64 = sqlx::query_scalar("SELECT c.password_version FROM local_credentials c JOIN accounts a ON a.id = c.account_id
            JOIN organization_members m ON m.account_id = a.id AND m.organization_id = $2
            WHERE c.account_id = $1 AND a.status = 'active' AND m.active")
            .bind(account).bind(org).fetch_optional(&mut *tx).await?.ok_or(AuthError::NotFound)?;
        let secret = Secret::mint()?;
        sqlx::query("INSERT INTO password_reset_tokens (id, account_id, verifier, password_version, expires_at)
            VALUES ($1, $2, $3, $4, clock_timestamp() + interval '10 minutes')")
            .bind(secret.id).bind(account).bind(secret.verifier().as_slice()).bind(version).execute(&mut *tx).await?;
        tx.commit().await?;
        Ok(PasswordResetIssued {
            reset_path: format!(
                "{}reset-password/{}",
                self.base_path,
                secret.encode(RESET_PREFIX)
            ),
        })
    }

    pub(super) async fn complete_reset(&self, token: &str, new_password: String) -> Result<()> {
        self.require_local()?;
        let secret = Secret::parse(token, RESET_PREFIX)?;
        let (account, verifier): (Uuid, Vec<u8>) = sqlx::query_as(
            "SELECT account_id, verifier FROM password_reset_tokens
            WHERE id = $1 AND consumed_at IS NULL AND expires_at > clock_timestamp()",
        )
        .bind(secret.id)
        .fetch_optional(&self.pool)
        .await?
        .ok_or(AuthError::Unauthorized)?;
        if !matches_digest(&verifier, &secret.verifier()) {
            return Err(AuthError::Unauthorized);
        }
        let replacement = self.hash_password(new_password).await?;
        let mut tx = self.begin().await?;
        lock_accounts(&mut tx, &[account]).await?;
        let version: i64 = sqlx::query_scalar("UPDATE password_reset_tokens p SET consumed_at = clock_timestamp() FROM accounts a
            WHERE p.id = $1 AND p.account_id = $2 AND a.id = p.account_id AND a.status = 'active'
            AND p.consumed_at IS NULL AND p.expires_at > clock_timestamp() RETURNING p.password_version")
            .bind(secret.id).bind(account).fetch_optional(&mut *tx).await?.ok_or(AuthError::Unauthorized)?;
        let changes = replace_password(&mut tx, account, version, &replacement).await?;
        changes.commit(tx).await?;
        Ok(())
    }

    pub(super) async fn owner_disable(
        &self,
        session: &VerifiedSession,
        target: Uuid,
    ) -> Result<()> {
        self.limiter
            .check("account-disable", session.account_id(), 10)?;
        self.require_local()?;
        let session = &self.verify_provider_session(session.clone()).await?;
        let mut tx = self.begin().await?;
        let org = self.lock_owner_action(&mut tx, session, target).await?;
        match org_role(&mut tx, org, target).await? {
            Some(OrgRole::Owner) => ensure_other_org_owner(&mut tx, org, target).await?,
            Some(_) => (),
            None => return Err(AuthError::NotFound),
        }
        let changes = disable_account(&mut tx, target, DisableSource::Local).await?;
        changes.commit(tx).await?;
        Ok(())
    }

    async fn lock_owner_action(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        session: &VerifiedSession,
        target: Uuid,
    ) -> Result<Uuid> {
        let org = self
            .authority
            .fixed_organization(tx)
            .await?
            .ok_or(AuthError::NotFound)?
            .organization_id;
        lock_accounts(tx, &[session.account_id(), target]).await?;
        self.authority.lock_org_exclusive(tx, org).await?;
        let caller = self.recheck_caller(tx, session).await?;
        self.require_owner(tx, caller, org).await?;
        Ok(org)
    }

    async fn hash_password(&self, password: String) -> Result<String> {
        if !(12..=1024).contains(&password.len()) {
            return Err(AuthError::Invalid);
        }
        let slot = self
            .password_workers
            .clone()
            .try_acquire_owned()
            .map_err(|_| AuthError::RateLimited)?;
        let salt = random::<RECOMMENDED_SALT_LEN>()?;
        tokio::task::spawn_blocking(move || {
            let _slot = slot;
            Argon2::default()
                .hash_password_with_salt(password.as_bytes(), &salt)
                .map(|hash| hash.to_string())
                .map_err(|_| AuthError::Internal)
        })
        .await
        .map_err(|_| AuthError::Internal)?
    }

    async fn verify_password(&self, password: String, hash: String) -> Result<bool> {
        if password.len() > 1024 {
            return Ok(false);
        }
        let slot = self
            .password_workers
            .clone()
            .try_acquire_owned()
            .map_err(|_| AuthError::RateLimited)?;
        tokio::task::spawn_blocking(move || {
            let _slot = slot;
            let parsed = PasswordHash::new(&hash).map_err(|_| AuthError::Internal)?;
            Ok(Argon2::default()
                .verify_password(password.as_bytes(), &parsed)
                .is_ok())
        })
        .await
        .map_err(|_| AuthError::Internal)?
    }
}

pub(super) fn normalize_email(email: &str) -> Result<String> {
    let email = email.trim();
    let (local, domain) = email.split_once('@').ok_or(AuthError::Invalid)?;
    if !email.is_ascii()
        || email.len() > 254
        || local.is_empty()
        || domain.is_empty()
        || domain.contains('@')
        || email
            .bytes()
            .any(|b| b.is_ascii_whitespace() || b.is_ascii_control())
    {
        return Err(AuthError::Invalid);
    }
    Ok(email.to_ascii_lowercase())
}

async fn register(
    tx: &mut Transaction<'_, Postgres>,
    email: &str,
    name: &str,
    password: &str,
    must_change: bool,
) -> Result<Uuid> {
    if name.trim().is_empty() || name.len() > 200 || name.contains('\0') {
        return Err(AuthError::Invalid);
    }
    let account = Authority::register_account(tx, Some(email), name).await?;
    let inserted = sqlx::query(
        "INSERT INTO local_credentials (account_id, email, password_hash, must_change_password)
        VALUES ($1, $2, $3, $4) ON CONFLICT (email) DO NOTHING",
    )
    .bind(account)
    .bind(email)
    .bind(password)
    .bind(must_change)
    .execute(&mut **tx)
    .await?;
    if inserted.rows_affected() != 1 {
        return Err(AuthError::Conflict);
    }
    Ok(account)
}

async fn insert_session(
    db: &mut PgConnection,
    account: Uuid,
    version: i64,
    must_change_password: bool,
) -> Result<NewSession> {
    let secret = Secret::mint()?;
    sqlx::query(
        "INSERT INTO bff_sessions (id, account_id, verifier, password_version, expires_at)
        VALUES ($1, $2, $3, $4, clock_timestamp() + interval '168 hours')",
    )
    .bind(secret.id)
    .bind(account)
    .bind(secret.verifier().as_slice())
    .bind(version)
    .execute(db)
    .await?;
    Ok(NewSession {
        secret,
        account_id: account,
        must_change_password,
    })
}

async fn replace_password(
    db: &mut PgConnection,
    account: Uuid,
    version: i64,
    hash: &str,
) -> Result<crate::presence::Changes> {
    let result = sqlx::query(
        "UPDATE local_credentials SET password_hash = $3, password_version = password_version + 1,
        must_change_password = false WHERE account_id = $1 AND password_version = $2",
    )
    .bind(account)
    .bind(version)
    .bind(hash)
    .execute(&mut *db)
    .await?;
    if result.rows_affected() != 1 {
        return Err(AuthError::Unauthorized);
    }
    revoke_sessions(db, account, None).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn argon2_phc_remains_compatible_with_existing_credentials() {
        // Generated by argon2 0.5.3 with this password and salt.
        let legacy = "$argon2id$v=19$m=19456,t=2,p=1$b3dsc3BhY2UtZml4dHVyZQ$gFy0n9ne2coPtvCL2VBKV0vzuyG13SfQIrzqkZ6vBgk";
        let password = b"legacy-password-fixture";
        let argon2 = Argon2::default();
        let hash = argon2
            .hash_password_with_salt(password, b"owlspace-fixture")
            .unwrap();
        assert_eq!(hash.to_string(), legacy);
        assert!(
            argon2
                .verify_password(password, &PasswordHash::new(legacy).unwrap())
                .is_ok()
        );

        let dummy = PasswordHash::new(DUMMY_HASH).unwrap();
        assert!(matches!(
            argon2.verify_password(password, &dummy),
            Err(argon2::password_hash::Error::PasswordInvalid)
        ));
    }
}
