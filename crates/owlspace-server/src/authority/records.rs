use sqlx::PgConnection;
use uuid::Uuid;

use super::{AuthorityError, AuthorizedHuman, InviteScope, Result};

pub(super) async fn audit(
    db: &mut PgConnection,
    scope: InviteScope,
    actor: AuthorizedHuman,
    operation: &str,
    target: Uuid,
) -> Result<()> {
    let (org, workspace) = scope.ids();
    sqlx::query(
        "INSERT INTO audit_events (id, organization_id, workspace_id, actor_account_id, actor_principal_id, operation, target_id)
         VALUES ($1, $2, $3, $4, $5, $6, $7)",
    ).bind(Uuid::new_v4()).bind(org).bind(workspace).bind(workspace.is_none().then_some(actor.account_id)).bind(actor.principal_id).bind(operation).bind(target)
        .execute(db).await?;
    Ok(())
}

/// The governing Organization or Workspace lock serializes lookup and insertion.
pub(super) struct Idempotency<'a> {
    pub scope: InviteScope,
    pub actor: AuthorizedHuman,
    pub operation: &'static str,
    pub key: &'a str,
    pub hash: [u8; 32],
}

impl Idempotency<'_> {
    pub async fn replay(&self, db: &mut PgConnection) -> Result<Option<Uuid>> {
        if !(1..=255).contains(&self.key.len()) {
            return Err(AuthorityError::Invalid("invalid idempotency key length"));
        }
        let (org, workspace) = self.scope.ids();
        let existing: Option<(Uuid, Vec<u8>)> = sqlx::query_as(
            "SELECT result_id, request_hash FROM idempotency_records WHERE organization_id = $1 AND workspace_id IS NOT DISTINCT FROM $2
             AND actor_account_id IS NOT DISTINCT FROM $3 AND actor_principal_id IS NOT DISTINCT FROM $4 AND operation = $5 AND key = $6
             AND expires_at > clock_timestamp()",
        ).bind(org).bind(workspace).bind(workspace.is_none().then_some(self.actor.account_id)).bind(self.actor.principal_id).bind(self.operation).bind(self.key)
            .fetch_optional(db).await?;
        match existing {
            Some((id, hash)) if hash == self.hash => Ok(Some(id)),
            Some(_) => Err(AuthorityError::IdempotencyConflict),
            None => Ok(None),
        }
    }

    pub async fn record(&self, db: &mut PgConnection, result: Uuid) -> Result<()> {
        let (org, workspace) = self.scope.ids();
        sqlx::query(
            "INSERT INTO idempotency_records (organization_id, workspace_id, actor_account_id, actor_principal_id,
                                             operation, key, request_hash, result_id, expires_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, clock_timestamp() + interval '24 hours')
             ON CONFLICT (organization_id, workspace_id, actor_account_id, actor_principal_id, operation, key)
             DO UPDATE SET request_hash = EXCLUDED.request_hash, result_id = EXCLUDED.result_id, expires_at = EXCLUDED.expires_at",
        ).bind(org).bind(workspace).bind(workspace.is_none().then_some(self.actor.account_id)).bind(self.actor.principal_id).bind(self.operation).bind(self.key)
            .bind(self.hash.as_slice()).bind(result).execute(db).await?;
        Ok(())
    }
}
