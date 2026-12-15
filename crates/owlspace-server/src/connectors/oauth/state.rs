//! Short transactions for authorization state and demand-driven token rotation.

use owlspace_types::connectors::ConnectorAuthKind;
use sqlx::{AssertSqlSafe, Postgres, Transaction};
use time::OffsetDateTime;
use tokio::time::Instant;

use crate::auth::AuthService;

use super::{
    Bundle, Connectors, Error, Exchanged, Pending, Start, Stored, Uuid, hash_state, secrets, stored,
};
use crate::connectors::store::{CONFIG, Configuration, Remote, clear_flows, clear_tools};

#[derive(sqlx::FromRow)]
struct AuthorizationFlow {
    organization_id: Uuid,
    connector_id: Uuid,
    configuration_revision: i64,
    encrypted_pending: Vec<u8>,
    key_version: i16,
    endpoint_url: String,
}

impl Connectors {
    pub(crate) async fn save_oauth_flow(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        configuration: &Configuration,
        session: Uuid,
        start: &Start,
    ) -> Result<OffsetDateTime, Error> {
        let revision: Option<i64> = sqlx::query_scalar(
            "SELECT configuration_revision FROM connectors
            WHERE (organization_id,id) = ($1,$2) AND auth_kind = 'oauth2' AND enabled FOR UPDATE",
        )
        .bind(configuration.organization_id)
        .bind(configuration.id)
        .fetch_optional(&mut **tx)
        .await?;
        if revision != Some(configuration.revision) {
            return Err(Error::Revision);
        }
        let key_version = secrets::KEY_VERSION;
        let binding = secrets::Binding {
            key_version,
            ..configuration.binding()
        };
        let encrypted = self.key.as_ref().ok_or(Error::Encryption)?.seal(
            &binding,
            Some(&start.state_hash),
            &start.pending,
        )?;
        sqlx::query(
            "DELETE FROM connector_auth_flows
            WHERE (organization_id,connector_id) = ($1,$2) AND expires_at <= statement_timestamp()",
        )
        .bind(configuration.organization_id)
        .bind(configuration.id)
        .execute(&mut **tx)
        .await?;
        Ok(sqlx::query_scalar("INSERT INTO connector_auth_flows (state_hash,organization_id,connector_id,
            bff_session_id,configuration_revision,expires_at,encrypted_pending,key_version)
            VALUES ($1,$2,$3,$4,$5,statement_timestamp() + interval '10 minutes',$6,$7) RETURNING expires_at")
            .bind(start.state_hash.as_slice()).bind(configuration.organization_id).bind(configuration.id)
            .bind(session).bind(configuration.revision).bind(encrypted).bind(key_version).fetch_one(&mut **tx).await?)
    }

    pub(crate) async fn read_oauth_flow(
        &self,
        auth: &AuthService,
        session: Uuid,
        state: &str,
    ) -> Result<(Uuid, Uuid, i64, Pending), Error> {
        let hash = hash_state(state)?;
        let mut tx = auth.begin_read().await?;
        let row: AuthorizationFlow = sqlx::query_as("SELECT f.organization_id,f.connector_id,
                f.configuration_revision,f.encrypted_pending,f.key_version,c.endpoint_url
            FROM connector_auth_flows f JOIN connectors c
              ON (c.organization_id,c.id,c.configuration_revision) = (f.organization_id,f.connector_id,f.configuration_revision)
            WHERE f.state_hash = $1 AND f.bff_session_id = $2 AND f.expires_at > statement_timestamp()
              AND c.auth_kind = 'oauth2' AND c.enabled")
            .bind(hash.as_slice()).bind(session).fetch_optional(&mut *tx).await?.ok_or(Error::NotFound)?;
        tx.commit().await?;
        let binding = secrets::Binding {
            organization_id: row.organization_id,
            connector_id: row.connector_id,
            key_version: row.key_version,
            auth_kind: ConnectorAuthKind::OAuth2,
            endpoint_url: &row.endpoint_url,
        };
        let pending = self.key.as_ref().ok_or(Error::Encryption)?.open(
            &binding,
            Some(&hash),
            &row.encrypted_pending,
        )?;
        Ok((
            row.organization_id,
            row.connector_id,
            row.configuration_revision,
            pending,
        ))
    }

    pub(crate) async fn claim_oauth_flow(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        configuration: &Configuration,
        revision: i64,
        session: Uuid,
        state: &str,
    ) -> Result<i64, Error> {
        if configuration.revision != revision {
            return Err(Error::Revision);
        }
        let hash = hash_state(state)?;
        // Serialize on the connector before consuming state, like flow creation and replacement.
        lock_revision(tx, configuration).await?;
        let claimed: Option<i64> = sqlx::query_scalar("UPDATE connectors c
            SET configuration_revision = c.configuration_revision + 1, updated_at = clock_timestamp()
            WHERE (c.organization_id,c.id,c.configuration_revision) = ($1,$2,$3) AND c.auth_kind = 'oauth2'
              AND c.enabled AND (c.refresh_deadline IS NULL OR c.refresh_deadline <= clock_timestamp()) AND EXISTS (SELECT 1 FROM connector_auth_flows f WHERE f.state_hash = $4
                AND f.bff_session_id = $5 AND f.expires_at > clock_timestamp()
                AND (f.organization_id,f.connector_id,f.configuration_revision) = (c.organization_id,c.id,c.configuration_revision))
            RETURNING c.configuration_revision")
            .bind(configuration.organization_id).bind(configuration.id).bind(configuration.revision)
            .bind(hash.as_slice()).bind(session).fetch_optional(&mut **tx).await?;
        let revision = claimed.ok_or(Error::Revision)?;
        clear_flows(tx, configuration.organization_id, configuration.id).await?;
        Ok(revision)
    }

    pub(crate) async fn finish_oauth_flow(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        configuration: &Configuration,
        revision: i64,
        tokens: Exchanged,
    ) -> Result<(), Error> {
        if configuration.revision != revision {
            return Err(Error::Revision);
        }
        let version = secrets::KEY_VERSION;
        let binding = secrets::Binding {
            key_version: version,
            ..configuration.binding()
        };
        let encrypted = self.key.as_ref().ok_or(Error::Encryption)?.seal(
            &binding,
            None,
            &Stored::Connected(tokens.0),
        )?;
        let changed = sqlx::query("UPDATE connectors SET encrypted_secret = $4, key_version = $5,
             status = 'ready', last_error = NULL,
             token_version = token_version + 1, refresh_deadline = NULL, updated_at = clock_timestamp(),
             server_instructions = NULL, catalog_refreshed_at = NULL
             WHERE (organization_id,id,configuration_revision) = ($1,$2,$3) AND auth_kind = 'oauth2' AND enabled")
            .bind(configuration.organization_id).bind(configuration.id).bind(revision).bind(encrypted).bind(version)
            .execute(&mut **tx).await?;
        if changed.rows_affected() == 0 {
            return Err(Error::Revision);
        }
        clear_flows(tx, configuration.organization_id, configuration.id).await?;
        clear_tools(tx, configuration.organization_id, configuration.id).await?;
        Ok(())
    }

    pub(crate) async fn oauth_disconnect(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        configuration: &Configuration,
    ) -> Result<(), Error> {
        if configuration.auth_kind != ConnectorAuthKind::OAuth2 {
            return Err(Error::Invalid("connector does not use OAuth 2"));
        }
        // Serialize with refresh completion, which changes the credential without changing the configuration revision.
        lock_revision(tx, configuration).await?;
        let row = load_oauth(
            tx,
            configuration.organization_id,
            configuration.id,
            configuration.revision,
        )
        .await?;
        let encrypted = self.only_static(&row)?;
        sqlx::query("UPDATE connectors SET encrypted_secret = $3,
            status = CASE WHEN enabled THEN 'needs_auth' ELSE 'disabled' END,
            last_error = NULL, server_instructions = NULL, catalog_refreshed_at = NULL,
            configuration_revision = configuration_revision + 1, token_version = token_version + 1, refresh_deadline = NULL,
            updated_at = clock_timestamp() WHERE (organization_id,id) = ($1,$2)")
            .bind(row.organization_id).bind(row.id).bind(encrypted).execute(&mut **tx).await?;
        clear_flows(tx, row.organization_id, row.id).await?;
        clear_tools(tx, row.organization_id, row.id).await?;
        Ok(())
    }

    fn only_static(&self, row: &Configuration) -> Result<Option<Vec<u8>>, Error> {
        let binding = row.binding();
        let client = stored(self.key.as_ref(), &binding, row.encrypted_secret.as_deref())?
            .and_then(Stored::into_static);
        client
            .map(|client| {
                self.key.as_ref().ok_or(Error::Encryption)?.seal(
                    &binding,
                    None,
                    &Stored::Static(client),
                )
            })
            .transpose()
    }

    /// Fence an edit that preserves credentials and report whether re-enabling restores a connection.
    pub(in crate::connectors) async fn prepare_oauth_edit(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        configuration: &Configuration,
    ) -> Result<bool, Error> {
        lock_revision(tx, configuration).await?;
        let mut row = load_oauth(
            tx,
            configuration.organization_id,
            configuration.id,
            configuration.revision,
        )
        .await?;
        if row.refresh_deadline.is_some() {
            row.enabled = configuration.enabled;
            if !row.claim_expired
                || !self
                    .retire_refresh(tx, &row, row.token_version, Claim::Expired)
                    .await?
            {
                return Err(Error::Busy);
            }
            return Ok(false);
        }
        Ok(row.status == "disabled"
            && matches!(
                stored(
                    self.key.as_ref(),
                    &row.binding(),
                    row.encrypted_secret.as_deref()
                )?,
                Some(Stored::Connected(_))
            ))
    }

    pub(in crate::connectors) async fn invalidate_oauth(
        &self,
        auth: &AuthService,
        remote: &Remote,
        version: i64,
    ) -> Result<(), Error> {
        let mut tx = auth.begin().await?;
        let row: Option<Configuration> = sqlx::query_as(AssertSqlSafe(format!(
            "SELECT {CONFIG} FROM connectors c WHERE (c.organization_id,c.id,c.token_version) = ($1,$2,$3)
            AND c.auth_kind = 'oauth2' AND c.refresh_deadline IS NULL AND c.status IN ('ready','error','disabled') FOR UPDATE"
        )))
        .bind(remote.organization_id).bind(remote.id).bind(version)
        .fetch_optional(&mut *tx).await?;
        if let Some(row) = row {
            self.retire_refresh(&mut tx, &row, version, Claim::Idle)
                .await?;
        }
        tx.commit().await?;
        Ok(())
    }

    pub(in crate::connectors) async fn oauth_headers(
        &self,
        auth: &AuthService,
        configuration: &Configuration,
    ) -> Result<(secrets::Headers, i64), Error> {
        let wait_until = Instant::now() + std::time::Duration::from_secs(3);
        let mut backoff = std::time::Duration::from_millis(25);
        let mut latest = None;
        loop {
            let row = latest.as_ref().unwrap_or(configuration);
            if row.needs_auth() {
                return Err(Error::NeedsAuth);
            }
            let Some(Stored::Connected(bundle)) = stored(
                self.key.as_ref(),
                &row.binding(),
                row.encrypted_secret.as_deref(),
            )?
            else {
                return Err(Error::NeedsAuth);
            };
            if row.refresh_deadline.is_none() {
                let now = OffsetDateTime::now_utc();
                let refreshed = row.token_version != configuration.token_version
                    || configuration.refresh_deadline.is_some();
                let skew = if refreshed || bundle.refresh_token.is_none() {
                    time::Duration::ZERO
                } else {
                    time::Duration::seconds(60)
                };
                if bundle.expires_at.is_none_or(|expires| expires > now + skew) {
                    return Ok((bundle.headers()?, row.token_version));
                }
                if bundle.refresh_token.is_none() {
                    if self
                        .fail_refresh(auth, row, row.token_version, Claim::Idle)
                        .await?
                    {
                        return Err(Error::NeedsAuth);
                    }
                } else if let Some(version) = claim_refresh(auth, row).await? {
                    return self.rotate(auth, row, version, bundle).await;
                }
            } else if row.claim_expired
                && self
                    .fail_refresh(auth, row, row.token_version, Claim::Expired)
                    .await?
            {
                return Err(Error::NeedsAuth);
            }
            if Instant::now() >= wait_until {
                return Err(Error::Busy);
            }
            tokio::time::sleep_until((Instant::now() + backoff).min(wait_until)).await;
            backoff = (backoff * 2).min(std::time::Duration::from_millis(200));
            let mut tx = auth.begin_read().await?;
            latest = Some(
                load_oauth(
                    &mut tx,
                    configuration.organization_id,
                    configuration.id,
                    configuration.revision,
                )
                .await?,
            );
            tx.commit().await?;
        }
    }

    async fn rotate(
        &self,
        auth: &AuthService,
        row: &Configuration,
        version: i64,
        mut bundle: Bundle,
    ) -> Result<(secrets::Headers, i64), Error> {
        let refresh = bundle.refresh_token.as_deref().ok_or(Error::NeedsAuth)?;
        let token = self
            .token_request(
                &bundle.client,
                &bundle.token_endpoint,
                &bundle.resource,
                vec![("grant_type", "refresh_token"), ("refresh_token", refresh)],
            )
            .await;
        let Some(token) = token else {
            self.fail_refresh(auth, row, version, Claim::Owned).await?;
            return Err(Error::NeedsAuth);
        };
        bundle.apply(token);
        let key = self.key.as_ref().ok_or(Error::Encryption)?;
        let value = Stored::Connected(bundle);
        let encrypted = key.seal(&row.binding(), None, &value)?;
        let mut tx = auth.begin().await?;
        // Evaluate the deadline after any wait for a row lock.
        lock_revision(&mut tx, row).await?;
        let updated = sqlx::query("UPDATE connectors SET encrypted_secret = $5, refresh_deadline = NULL,
            updated_at = clock_timestamp() WHERE (organization_id,id,configuration_revision,token_version)
            = ($1,$2,$3,$4) AND refresh_deadline IS NOT NULL AND refresh_deadline > clock_timestamp()")
            .bind(row.organization_id).bind(row.id).bind(row.revision).bind(version).bind(encrypted)
            .execute(&mut *tx).await?;
        tx.commit().await?;
        if updated.rows_affected() == 0 {
            return Err(
                if self
                    .fail_refresh(auth, row, version, Claim::Expired)
                    .await?
                {
                    Error::NeedsAuth
                } else {
                    Error::Revision
                },
            );
        }
        let Stored::Connected(bundle) = value else {
            unreachable!()
        };
        Ok((bundle.headers()?, version))
    }

    async fn fail_refresh(
        &self,
        auth: &AuthService,
        row: &Configuration,
        version: i64,
        claim: Claim,
    ) -> Result<bool, Error> {
        let mut tx = auth.begin().await?;
        let retired = self.retire_refresh(&mut tx, row, version, claim).await?;
        tx.commit().await?;
        Ok(retired)
    }

    async fn retire_refresh(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        row: &Configuration,
        version: i64,
        claim: Claim,
    ) -> Result<bool, Error> {
        let encrypted = self.only_static(row)?;
        let condition = match claim {
            Claim::Idle => "refresh_deadline IS NULL",
            Claim::Owned => "refresh_deadline IS NOT NULL",
            Claim::Expired => "refresh_deadline <= clock_timestamp()",
        };
        let updated = sqlx::query(AssertSqlSafe(format!("UPDATE connectors SET encrypted_secret = $5,
            status = CASE WHEN $6 THEN 'needs_auth' ELSE 'disabled' END,
            last_error = CASE WHEN $6 THEN 'connector requires OAuth authorization' END,
            token_version = token_version + 1, refresh_deadline = NULL, updated_at = clock_timestamp()
            WHERE (organization_id,id,configuration_revision,token_version) = ($1,$2,$3,$4) AND {condition}")))
            .bind(row.organization_id).bind(row.id).bind(row.revision).bind(version).bind(encrypted).bind(row.enabled)
            .execute(&mut **tx).await?;
        Ok(updated.rows_affected() != 0)
    }
}

enum Claim {
    Idle,
    Owned,
    Expired,
}

async fn load_oauth(
    tx: &mut Transaction<'_, Postgres>,
    organization_id: Uuid,
    id: Uuid,
    revision: i64,
) -> Result<Configuration, Error> {
    sqlx::query_as(AssertSqlSafe(format!(
        "SELECT {CONFIG} FROM connectors c WHERE (c.organization_id,c.id,c.configuration_revision) = ($1,$2,$3)"
    )))
    .bind(organization_id).bind(id).bind(revision)
    .fetch_optional(&mut **tx).await?.ok_or(Error::Revision)
}

async fn lock_revision(
    tx: &mut Transaction<'_, Postgres>,
    row: &Configuration,
) -> Result<(), Error> {
    sqlx::query_scalar::<_, Uuid>(
        "SELECT id FROM connectors
        WHERE (organization_id,id,configuration_revision) = ($1,$2,$3) FOR UPDATE",
    )
    .bind(row.organization_id)
    .bind(row.id)
    .bind(row.revision)
    .fetch_optional(&mut **tx)
    .await?
    .ok_or(Error::Revision)?;
    Ok(())
}

async fn claim_refresh(auth: &AuthService, row: &Configuration) -> Result<Option<i64>, Error> {
    // The token request times out before this deadline. An abandoned claim cannot be reclaimed.
    let mut tx = auth.begin().await?;
    let version = sqlx::query_scalar("UPDATE connectors SET token_version = token_version + 1,
        refresh_deadline = clock_timestamp() + interval '12 seconds' WHERE (organization_id,id,configuration_revision,token_version)
        = ($1,$2,$3,$4) AND enabled AND refresh_deadline IS NULL RETURNING token_version")
        .bind(row.organization_id).bind(row.id).bind(row.revision).bind(row.token_version)
        .fetch_optional(&mut *tx).await?;
    tx.commit().await?;
    Ok(version)
}
