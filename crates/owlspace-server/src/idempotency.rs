//! Workspace-scoped idempotency records shared by Core mutations.

use sqlx::PgConnection;
use uuid::Uuid;

use crate::authority::{AuthorityError, WorkspaceScope};

#[derive(Debug, thiserror::Error)]
pub(crate) enum Error {
    #[error(transparent)]
    Authority(#[from] AuthorityError),
    #[error(transparent)]
    Database(#[from] sqlx::Error),
    #[error("{0}")]
    Invalid(&'static str),
}

type Result<T> = std::result::Result<T, Error>;

pub(crate) struct Idempotency<'a> {
    scope: WorkspaceScope,
    account: Option<Uuid>,
    principal: Option<Uuid>,
    operation: &'static str,
    key: &'a str,
    hash: [u8; 32],
}

impl<'a> Idempotency<'a> {
    pub(crate) const fn scope(&self) -> WorkspaceScope {
        self.scope
    }

    pub(crate) const fn principal(&self) -> Option<Uuid> {
        self.principal
    }

    pub(crate) fn new_for_ids(
        scope: WorkspaceScope,
        (account, principal): (Option<Uuid>, Option<Uuid>),
        operation: &'static str,
        key: &'a str,
        request: &impl serde::Serialize,
    ) -> Result<Self> {
        use sha2::{Digest as _, Sha256};
        if !(1..=255).contains(&key.len()) {
            return Err(Error::Invalid("invalid idempotency key length"));
        }
        let bytes =
            serde_json::to_vec(request).map_err(|_| Error::Invalid("invalid idempotency input"))?;
        Ok(Self {
            scope,
            account,
            principal,
            operation,
            key,
            hash: Sha256::digest(bytes).into(),
        })
    }

    pub(crate) async fn replay(&self, db: &mut PgConnection) -> Result<Option<Uuid>> {
        let prior: Option<(Uuid, Vec<u8>)> = sqlx::query_as("SELECT result_id, request_hash FROM idempotency_records
            WHERE (organization_id,workspace_id,operation,key) = ($1,$2,$3,$4)
            AND actor_account_id IS NOT DISTINCT FROM $5 AND actor_principal_id IS NOT DISTINCT FROM $6
            AND expires_at > clock_timestamp()")
            .bind(self.scope.organization_id).bind(self.scope.workspace_id).bind(self.operation).bind(self.key)
            .bind(self.account).bind(self.principal).fetch_optional(db).await?;
        match prior {
            Some((id, hash)) if hash == self.hash => Ok(Some(id)),
            Some(_) => Err(AuthorityError::IdempotencyConflict.into()),
            None => Ok(None),
        }
    }

    pub(crate) async fn record(&self, db: &mut PgConnection, id: Uuid) -> Result<()> {
        sqlx::query("INSERT INTO idempotency_records (organization_id,workspace_id,actor_account_id,actor_principal_id,operation,key,request_hash,result_id,expires_at)
            VALUES ($1,$2,$3,$4,$5,$6,$7,$8,clock_timestamp() + interval '24 hours')
            ON CONFLICT (organization_id,workspace_id,actor_account_id,actor_principal_id,operation,key)
            DO UPDATE SET request_hash = EXCLUDED.request_hash, result_id = EXCLUDED.result_id,
                          expires_at = EXCLUDED.expires_at, created_at = EXCLUDED.created_at")
            .bind(self.scope.organization_id).bind(self.scope.workspace_id).bind(self.account).bind(self.principal)
            .bind(self.operation).bind(self.key).bind(self.hash.as_slice()).bind(id).execute(db).await?;
        Ok(())
    }
}
