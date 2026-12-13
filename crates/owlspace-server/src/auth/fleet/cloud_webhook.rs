use axum::http::HeaderMap;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use owlspace_types::cloud_agents::{
    CloudWebhookConfig, CloudWebhookSecretIssued, CloudWebhookSecretPut,
};
use ring::{
    hmac,
    rand::{SecureRandom as _, SystemRandom},
};
use serde::Deserialize;
use time::OffsetDateTime;
use uuid::Uuid;

use super::{Machine, cloud, lock_machine};
use crate::{
    auth::{AuthError, AuthService, Result, StepUpProof, VerifiedSession},
    authority::OrgRole,
    cloud_agents::Purpose,
};

impl AuthService {
    fn cloud_webhook_url(&self, machine: Uuid) -> String {
        format!("{}/api/cloud-agents/webhooks/{machine}", self.origin)
    }

    pub(super) async fn read_cloud_webhook(
        &self,
        session: &VerifiedSession,
        machine: Machine,
    ) -> Result<CloudWebhookConfig> {
        let mut tx = self.begin_read().await?;
        self.read_cloud_admin(&mut tx, session, machine.organization_id)
            .await?;
        let row = cloud::connection(&mut tx, machine, false).await?;
        tx.commit().await?;
        Ok(CloudWebhookConfig {
            webhook_url: self.cloud_webhook_url(machine.id),
            secret_configured: row.encrypted_webhook_secret.is_some(),
        })
    }

    pub(super) async fn rotate_cloud_webhook(
        &self,
        session: &VerifiedSession,
        proof: &StepUpProof,
        machine: Machine,
        input: CloudWebhookSecretPut,
    ) -> Result<CloudWebhookSecretIssued> {
        let mut tx = self.begin().await?;
        self.fence_organization(
            &mut tx,
            session,
            Some(proof),
            machine.organization_id,
            OrgRole::Admin,
        )
        .await?;
        self.authority
            .check_write_access(&mut tx, machine.organization_id)
            .await?;
        lock_machine(&mut tx, machine).await?;
        let row = cloud::connection(&mut tx, machine, true).await?;
        let secret = if let Some(secret) = input.webhook_secret {
            secret
        } else {
            let mut random = [0; 32];
            SystemRandom::new()
                .fill(&mut random)
                .map_err(|_| AuthError::Internal)?;
            format!("whsec_{}", STANDARD.encode(random))
        };
        let signing_key = decode_secret(&secret)?;
        let encrypted =
            self.cloud_key()?
                .seal(&row.secret_scope()?, Purpose::Webhook, &signing_key)?;
        sqlx::query("UPDATE cloud_service_connections SET encrypted_webhook_secret=$3,updated_at=statement_timestamp()
            WHERE (organization_id,machine_id)=($1,$2)")
            .bind(machine.organization_id).bind(machine.id).bind(encrypted).execute(&mut *tx).await?;
        tx.commit().await?;
        Ok(CloudWebhookSecretIssued {
            webhook_url: self.cloud_webhook_url(machine.id),
            secret_configured: true,
            webhook_secret: secret,
        })
    }

    pub(super) async fn receive_cloud_webhook(
        &self,
        machine: Uuid,
        headers: &HeaderMap,
        body: &[u8],
    ) -> Result<Option<OffsetDateTime>> {
        let mut tx = self.begin().await?;
        // machine_id has one globally unique owner, including during disconnect and key rotation.
        let org: Uuid = sqlx::query_scalar("SELECT organization_id FROM cloud_service_connections
            WHERE machine_id=$1 AND disconnected_at IS NULL AND encrypted_webhook_secret IS NOT NULL")
            .bind(machine).fetch_optional(&mut *tx).await?.ok_or(AuthError::NotFound)?;
        let row = cloud::connection(
            &mut tx,
            Machine {
                organization_id: org,
                id: machine,
            },
            true,
        )
        .await?;
        let envelope = row
            .encrypted_webhook_secret
            .as_ref()
            .ok_or(AuthError::NotFound)?;
        let key = self
            .cloud_key()?
            .open(&row.secret_scope()?, Purpose::Webhook, envelope)?;
        let now = OffsetDateTime::now_utc();
        let webhook_id = verify(headers, body, &key, now.unix_timestamp())?;
        let event: Event = serde_json::from_slice(body).map_err(|_| AuthError::Invalid)?;
        if event.kind.is_empty() || event.kind.len() > 256 {
            return Err(AuthError::Invalid);
        }
        let inserted = sqlx::query("INSERT INTO cloud_webhook_deliveries (organization_id,machine_id,webhook_id,event_type)
            VALUES ($1,$2,$3,$4) ON CONFLICT DO NOTHING")
            .bind(org).bind(machine).bind(webhook_id).bind(event.kind).execute(&mut *tx).await?.rows_affected() != 0;
        let nudged = if inserted {
            // Provider-specific matching/observations belong to the reconciler. Waking this
            // connection never treats the event as a receipt, heartbeat, or completion.
            sqlx::query(
                "UPDATE cloud_delivery_runs SET next_poll_at=statement_timestamp()
                WHERE (organization_id,machine_id)=($1,$2) AND stop_confirmed_at IS NULL
                AND state NOT IN ('succeeded','failed','superseded','stopped')",
            )
            .bind(org)
            .bind(machine)
            .execute(&mut *tx)
            .await?
            .rows_affected()
                != 0
        } else {
            false
        };
        tx.commit().await?;
        Ok(nudged.then_some(now))
    }
}

#[derive(Deserialize)]
struct Event {
    #[serde(rename = "type")]
    kind: String,
}

fn decode_secret(secret: &str) -> Result<Vec<u8>> {
    let raw = secret.strip_prefix("whsec_").ok_or(AuthError::Invalid)?;
    if !(32..=128).contains(&raw.len()) {
        return Err(AuthError::Invalid);
    }
    let key = STANDARD.decode(raw).map_err(|_| AuthError::Invalid)?;
    if key.len() < 24 {
        return Err(AuthError::Invalid);
    }
    Ok(key)
}

fn header<'a>(headers: &'a HeaderMap, name: &'static str) -> Result<&'a str> {
    let mut values = headers.get_all(name).iter();
    let value = values
        .next()
        .and_then(|value| value.to_str().ok())
        .ok_or(AuthError::Unauthorized)?;
    if values.next().is_some() || value.is_empty() {
        return Err(AuthError::Unauthorized);
    }
    Ok(value)
}

fn verify<'a>(headers: &'a HeaderMap, body: &[u8], key: &[u8], now: i64) -> Result<&'a str> {
    let id = header(headers, "webhook-id")?;
    let timestamp = header(headers, "webhook-timestamp")?;
    let signatures = header(headers, "webhook-signature")?;
    if id.len() > 256
        || !id
            .bytes()
            .all(|byte| byte.is_ascii_graphic() && byte != b'.')
        || !timestamp.bytes().all(|byte| byte.is_ascii_digit())
        || timestamp
            .parse::<i64>()
            .map_or(true, |value| value.abs_diff(now) > 300)
    {
        return Err(AuthError::Unauthorized);
    }
    let input = [id.as_bytes(), b".", timestamp.as_bytes(), b".", body].concat();
    let key = hmac::Key::new(hmac::HMAC_SHA256, key);
    if signatures
        .split_ascii_whitespace()
        .filter_map(|value| value.strip_prefix("v1,"))
        .filter_map(|value| STANDARD.decode(value).ok())
        .any(|signature| hmac::verify(&key, &input, &signature).is_ok())
    {
        Ok(id)
    } else {
        Err(AuthError::Unauthorized)
    }
}
