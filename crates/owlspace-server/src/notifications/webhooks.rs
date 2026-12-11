//! Scoped signing keys and the public outbound event projection.

use reqwest::header::{CONTENT_TYPE, HeaderMap, HeaderValue};
use ring::{
    aead,
    error::Unspecified,
    hmac,
    rand::{SecureRandom, SystemRandom},
};
use serde::Serialize;
use sqlx::{PgConnection, PgPool};
use time::{OffsetDateTime, UtcOffset};
use uuid::Uuid;

use crate::{
    authority::{AuthorityError, WorkspaceScope},
    events::WorkspaceEventInput,
};

pub(crate) const EVENT_TYPES: &[&str] = &[
    "card.comment_deleted",
    "card.comment_updated",
    "card.commented",
    "card.created",
    "card.moved",
];

#[derive(sqlx::FromRow)]
pub(super) struct EncryptionSample {
    id: Uuid,
    organization_id: Uuid,
    workspace_id: Option<Uuid>,
    signing_secret_envelope: Vec<u8>,
}

impl EncryptionSample {
    pub(super) fn verify(&self, key: &EncryptionKey) -> Result<(), Unspecified> {
        key.open(
            self.id,
            self.organization_id,
            self.workspace_id,
            &self.signing_secret_envelope,
        )
        .map(|_| ())
    }
}

pub(super) async fn encryption_sample(pool: &PgPool) -> sqlx::Result<Option<EncryptionSample>> {
    sqlx::query_as(
        "SELECT id, organization_id, workspace_id, signing_secret_envelope
         FROM outbound_webhooks ORDER BY id LIMIT 1",
    )
    .fetch_optional(pool)
    .await
}

pub(crate) struct EncryptionKey(aead::LessSafeKey);

impl EncryptionKey {
    pub(crate) fn new(key: [u8; 32]) -> Result<Self, Unspecified> {
        aead::UnboundKey::new(&aead::AES_256_GCM, &key)
            .map(aead::LessSafeKey::new)
            .map(Self)
    }

    pub(crate) fn seal(
        &self,
        id: Uuid,
        org: Uuid,
        workspace: Option<Uuid>,
        mut secret: [u8; 32],
    ) -> Result<[u8; 61], Unspecified> {
        let mut nonce = [0; 12];
        SystemRandom::new().fill(&mut nonce)?;
        let tag = self.0.seal_in_place_separate_tag(
            aead::Nonce::assume_unique_for_key(nonce),
            aad(id, org, workspace),
            &mut secret,
        )?;
        let mut envelope = [0; 61];
        envelope[0] = 1;
        envelope[1..13].copy_from_slice(&nonce);
        envelope[13..45].copy_from_slice(&secret);
        envelope[45..].copy_from_slice(tag.as_ref());
        Ok(envelope)
    }

    pub(crate) fn open(
        &self,
        id: Uuid,
        org: Uuid,
        workspace: Option<Uuid>,
        envelope: &[u8],
    ) -> Result<hmac::Key, Unspecified> {
        let [1, rest @ ..] = envelope else {
            return Err(Unspecified);
        };
        let rest: &[u8; 60] = rest.try_into().map_err(|_| Unspecified)?;
        let (nonce, bytes) = rest.split_at(12);
        let mut bytes: [u8; 48] = bytes.try_into().map_err(|_| Unspecified)?;
        let nonce = aead::Nonce::try_assume_unique_for_key(nonce)?;
        let secret = self
            .0
            .open_in_place(nonce, aad(id, org, workspace), &mut bytes)?;
        Ok(hmac::Key::new(hmac::HMAC_SHA256, secret))
    }
}

fn aad(id: Uuid, org: Uuid, workspace: Option<Uuid>) -> aead::Aad<Vec<u8>> {
    let mut aad = b"v1\0outbound_webhook_secret\0".to_vec();
    aad.extend_from_slice(id.as_bytes());
    aad.extend_from_slice(org.as_bytes());
    if let Some(workspace) = workspace {
        aad.extend_from_slice(b"\x01");
        aad.extend_from_slice(workspace.as_bytes());
    } else {
        aad.extend_from_slice(b"\x00");
    }
    aead::Aad::from(aad)
}

#[derive(Serialize)]
struct Envelope<'a> {
    event_id: Uuid,
    event_type: &'a str,
    #[serde(with = "time::serde::rfc3339")]
    occurred_at: OffsetDateTime,
    organization_id: Uuid,
    workspace_id: Uuid,
    data: CardData<'a>,
}

#[derive(Serialize)]
struct CardData<'a> {
    card_id: Uuid,
    board_id: Uuid,
    revision: i64,
    #[serde(flatten)]
    detail: CardDetail<'a>,
}

#[derive(Serialize)]
#[serde(untagged)]
enum CardDetail<'a> {
    Created {},
    Moved {
        from_category: &'a str,
        to_category: &'a str,
    },
    Comment {
        comment_id: Uuid,
    },
}

fn project(scope: WorkspaceScope, event: &WorkspaceEventInput) -> Option<Envelope<'_>> {
    let payload = &event.payload;
    let detail = match event.event_type.as_str() {
        "card.created" => CardDetail::Created {},
        "card.moved" => CardDetail::Moved {
            from_category: payload["from_category"].as_str()?,
            to_category: payload["to_category"].as_str()?,
        },
        "card.commented" | "card.comment_updated" | "card.comment_deleted" => CardDetail::Comment {
            comment_id: payload["comment_id"].as_str()?.parse().ok()?,
        },
        _ => return None,
    };
    Some(Envelope {
        event_id: event.event_id,
        event_type: &event.event_type,
        occurred_at: event.occurred_at.to_offset(UtcOffset::UTC),
        organization_id: scope.organization_id,
        workspace_id: scope.workspace_id,
        data: CardData {
            card_id: event.resource_id,
            board_id: payload["board_id"].as_str()?.parse().ok()?,
            revision: event.resource_revision?,
            detail,
        },
    })
}

pub(crate) async fn enqueue(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    event: &WorkspaceEventInput,
) -> Result<Option<OffsetDateTime>, AuthorityError> {
    if event.resource_kind != "card" || !EVENT_TYPES.contains(&event.event_type.as_str()) {
        return Ok(None);
    }
    let envelope = project(scope, event).ok_or(AuthorityError::Invalid(
        "webhook event lacks its public projection",
    ))?;
    let raw_body = serde_json::to_vec(&envelope)
        .map_err(|_| AuthorityError::Invalid("cannot serialize webhook event"))?;
    // Lock the referenced registrations before inserting so a concurrent hard delete
    // cannot turn a source mutation into a foreign-key error.
    Ok(sqlx::query_scalar("WITH matching AS (
        SELECT h.id, h.scope_key FROM outbound_webhooks h JOIN workspaces w
          ON w.organization_id = h.organization_id AND w.id = $2
        WHERE h.organization_id = $1 AND h.enabled AND $4 = ANY(h.event_types)
          AND (h.workspace_id = w.id OR (h.workspace_id IS NULL AND w.inherit_org_webhooks))
        FOR KEY SHARE OF h
    ), inserted AS (
        INSERT INTO notification_deliveries (id, organization_id, workspace_id, kind, state,
            retry_at, webhook_id, webhook_scope_key, event_id, live_event_id, event_type, raw_body)
        SELECT gen_random_uuid(), $1, $2, 'webhook', 'pending', clock_timestamp(), id, scope_key, $3, $3, $4, $5
        FROM matching ON CONFLICT (webhook_id, event_id) WHERE kind = 'webhook' DO NOTHING
        RETURNING retry_at
    ) SELECT min(retry_at) FROM inserted")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(event.event_id)
        .bind(&event.event_type).bind(raw_body).fetch_one(db).await?)
}

pub(crate) fn headers(key: &hmac::Key, event_id: Uuid, timestamp: i64, body: &[u8]) -> HeaderMap {
    let mut mac = hmac::Context::with_key(key);
    mac.update(format!("{timestamp}.{event_id}.").as_bytes());
    mac.update(body);
    let signature = format!("v1={}", hex::encode(mac.sign()));
    let mut headers = HeaderMap::new();
    headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    headers.insert(
        "x-owlspace-event-id",
        event_id
            .to_string()
            .parse()
            .expect("UUID is a valid header"),
    );
    headers.insert("x-owlspace-timestamp", timestamp.into());
    headers.insert(
        "x-owlspace-signature",
        signature.parse().expect("hex is a valid header"),
    );
    headers
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrapping_binds_identity_and_scope_and_uses_fresh_nonces() {
        let key = EncryptionKey::new([1; 32]).unwrap();
        let wrong_key = EncryptionKey::new([2; 32]).unwrap();
        let (id, org, ws) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
        let secret = [3; 32];
        let mut envelope = key.seal(id, org, Some(ws), secret).unwrap();
        assert_ne!(envelope, key.seal(id, org, Some(ws), secret).unwrap());
        let opened = key.open(id, org, Some(ws), &envelope).unwrap();
        let expected = hmac::Key::new(hmac::HMAC_SHA256, &secret);
        assert_eq!(
            hmac::sign(&opened, b"test").as_ref(),
            hmac::sign(&expected, b"test").as_ref()
        );
        assert!(key.open(Uuid::new_v4(), org, Some(ws), &envelope).is_err());
        assert!(key.open(id, Uuid::new_v4(), Some(ws), &envelope).is_err());
        assert!(key.open(id, org, Some(Uuid::new_v4()), &envelope).is_err());
        assert!(key.open(id, org, None, &envelope).is_err());
        assert!(wrong_key.open(id, org, Some(ws), &envelope).is_err());
        envelope[60] ^= 1;
        assert!(key.open(id, org, Some(ws), &envelope).is_err());
    }
}
