//! Per-claim version observations, shared by Instruction and Memory tools.

use owlspace_types::{instructions::InstructionItem, memory::MemoryScope};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::{
    auth::{AuthError, AuthService},
    authority::WorkspaceScope,
    instructions::scope_name,
};

const MAX_KEYS: i64 = 2048;

#[derive(Clone, Copy)]
pub(crate) struct Claim {
    pub scope: WorkspaceScope,
    pub delivery: Uuid,
    pub generation: Uuid,
}

pub(crate) enum Refresh {
    Recorded,
    Stale,
    Limit,
}

#[derive(Clone, Copy)]
pub(crate) enum Kind {
    Instruction,
    Memory,
}

impl Kind {
    const fn name(self) -> &'static str {
        match self {
            Self::Instruction => "instruction",
            Self::Memory => "memory",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct Version {
    pub id: Uuid,
    pub revision: i64,
}

#[derive(Clone)]
pub(crate) struct Observation {
    pub kind: Kind,
    pub scope: MemoryScope,
    pub key: String,
    pub version: Option<Version>,
}

impl Observation {
    pub(crate) fn instruction(item: &InstructionItem) -> Self {
        Self {
            kind: Kind::Instruction,
            scope: item.scope,
            key: item.id.to_string(),
            version: Some(Version {
                id: item.id,
                revision: item.revision,
            }),
        }
    }
}

impl Claim {
    /// Called under the delivery row lock. Either record the entire batch or leave it unchanged.
    pub(crate) async fn record(
        self,
        db: &mut PgConnection,
        values: &[Observation],
    ) -> sqlx::Result<bool> {
        if values.is_empty() {
            return Ok(true);
        }
        let kinds: Vec<_> = values.iter().map(|v| v.kind.name()).collect();
        let scopes: Vec<_> = values.iter().map(|v| scope_name(v.scope)).collect();
        let keys: Vec<_> = values.iter().map(|v| v.key.as_str()).collect();
        let ids: Vec<_> = values
            .iter()
            .map(|v| v.version.map(|version| version.id))
            .collect();
        let revisions: Vec<_> = values
            .iter()
            .map(|v| v.version.map(|version| version.revision))
            .collect();
        let affected = sqlx::query(
            "WITH incoming AS (
                SELECT * FROM unnest($5::text[], $6::text[], $7::text[], $8::uuid[], $9::bigint[])
                  AS i(kind, scope, resource_key, observed_resource_id, observed_revision)
             ), existing AS (
                SELECT kind, scope, resource_key FROM delivery_context_observations
                WHERE (organization_id,workspace_id,delivery_id,claim_generation) = ($1,$2,$3,$4)
             ), admission AS (
                SELECT count(*) <= $10 AS allowed FROM (
                    SELECT kind, scope, resource_key FROM incoming UNION SELECT * FROM existing
                ) AS keys
             )
             INSERT INTO delivery_context_observations (organization_id,workspace_id,delivery_id,claim_generation,
                kind,scope,resource_key,observed_resource_id,observed_revision)
             SELECT $1,$2,$3,$4,kind,scope,resource_key,observed_resource_id,observed_revision
             FROM incoming WHERE (SELECT allowed FROM admission)
             ON CONFLICT (organization_id,workspace_id,delivery_id,claim_generation,kind,scope,resource_key)
             DO UPDATE SET observed_resource_id = EXCLUDED.observed_resource_id,
                observed_revision = EXCLUDED.observed_revision, updated_at = clock_timestamp()",
        )
        .bind(self.scope.organization_id).bind(self.scope.workspace_id).bind(self.delivery).bind(self.generation)
        .bind(kinds).bind(scopes).bind(keys).bind(ids).bind(revisions).bind(MAX_KEYS)
        .execute(db).await?.rows_affected();
        Ok(affected > 0)
    }

    /// Call only after dropping the read transaction. This transaction locks only the delivery.
    pub(crate) async fn refresh(
        self,
        auth: &AuthService,
        values: &[Observation],
    ) -> Result<Refresh, AuthError> {
        if values.is_empty() {
            return Ok(Refresh::Recorded);
        }
        let mut tx = auth.begin().await?;
        let outcome = if !self.lock_active(&mut tx).await? {
            Refresh::Stale
        } else if self.record(&mut tx, values).await? {
            Refresh::Recorded
        } else {
            Refresh::Limit
        };
        tx.commit().await?;
        Ok(outcome)
    }

    /// Lock this delivery and check the lease using the clock after acquiring the lock.
    pub(crate) async fn lock_active(self, db: &mut PgConnection) -> sqlx::Result<bool> {
        let active: Option<bool> = sqlx::query_scalar(
            "WITH locked AS MATERIALIZED (
                SELECT state, lease_until FROM deliveries
                WHERE (organization_id,workspace_id,id,claim_generation) = ($1,$2,$3,$4)
                FOR UPDATE
             ) SELECT state = 'claimed' AND COALESCE(lease_until > clock_timestamp(), false)
             FROM locked",
        )
        .bind(self.scope.organization_id)
        .bind(self.scope.workspace_id)
        .bind(self.delivery)
        .bind(self.generation)
        .fetch_optional(db)
        .await?;
        Ok(active == Some(true))
    }

    /// A complete namespace list also observes the absence of previously seen items.
    pub(crate) async fn missing_instructions(
        self,
        db: &mut PgConnection,
        scope: MemoryScope,
        present: &[Observation],
    ) -> sqlx::Result<Vec<Observation>> {
        let ids: Vec<_> = present.iter().map(|item| item.key.as_str()).collect();
        let missing: Vec<String> = sqlx::query_scalar(
            "SELECT resource_key FROM delivery_context_observations
             WHERE (organization_id,workspace_id,delivery_id,claim_generation) = ($1,$2,$3,$4)
               AND kind = 'instruction' AND scope = $5 AND observed_revision IS NOT NULL
               AND NOT (resource_key = ANY($6::text[]))",
        )
        .bind(self.scope.organization_id)
        .bind(self.scope.workspace_id)
        .bind(self.delivery)
        .bind(self.generation)
        .bind(scope_name(scope))
        .bind(ids)
        .fetch_all(db)
        .await?;
        Ok(missing
            .into_iter()
            .map(|key| Observation {
                kind: Kind::Instruction,
                scope,
                key,
                version: None,
            })
            .collect())
    }

    pub(crate) async fn agrees(
        self,
        db: &mut PgConnection,
        current: &Observation,
    ) -> sqlx::Result<bool> {
        let seen: Option<(Option<Uuid>, Option<i64>)> = sqlx::query_as(
            "SELECT observed_resource_id, observed_revision FROM delivery_context_observations
              WHERE (organization_id,workspace_id,delivery_id,claim_generation,kind,scope,resource_key)
                  = ($1,$2,$3,$4,$5,$6,$7)",
        ).bind(self.scope.organization_id).bind(self.scope.workspace_id).bind(self.delivery).bind(self.generation)
         .bind(current.kind.name()).bind(scope_name(current.scope)).bind(&current.key)
         .fetch_optional(db).await?;
        Ok(seen.is_none_or(|(id, revision)| {
            id.zip(revision)
                .map(|(id, revision)| Version { id, revision })
                == current.version
        }))
    }
}
