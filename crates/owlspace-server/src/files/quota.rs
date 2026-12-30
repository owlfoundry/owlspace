//! Storage counters, quota validation, and committed usage reporting.

use super::{
    Drive, FileActor, FileCaller, FileError, FileLimits, FileNamespace, Result, SpaceFiles,
    WorkspaceUsage,
};
use super::{chat, intents};
use crate::authority::{Authority, WorkspaceAction, WorkspaceScope};
use sqlx::{PgConnection, Postgres, Transaction};
use time::Duration;
use uuid::Uuid;

/// Capture only when metering is installed, and emit only net changes after commit.
#[derive(Default)]
pub(crate) struct StorageChanges(Vec<(FileNamespace, WorkspaceUsage)>);

impl StorageChanges {
    pub(crate) async fn capture(
        db: &mut PgConnection,
        authority: &Authority,
        scopes: impl IntoIterator<Item = impl Into<FileNamespace> + Send> + Send,
    ) -> sqlx::Result<Self> {
        let mut changes = Self::default();
        if authority.usage.enabled() {
            for scope in scopes {
                let scope = scope.into();
                changes.0.push((scope, namespace_usage(db, scope).await?));
            }
        }
        Ok(changes)
    }

    pub(crate) async fn deltas(
        self,
        db: &mut PgConnection,
    ) -> sqlx::Result<Vec<crate::UsageEvent>> {
        let mut events = Vec::new();
        for (scope, before) in self.0 {
            let after = namespace_usage(db, scope).await?;
            for (pool, used, reserved) in [
                (
                    crate::StoragePool::SpaceFiles,
                    after.space_files_bytes - before.space_files_bytes,
                    after.space_files_reserved_bytes - before.space_files_reserved_bytes,
                ),
                (
                    crate::StoragePool::ChatFiles,
                    after.chat_files_bytes - before.chat_files_bytes,
                    after.chat_files_reserved_bytes - before.chat_files_reserved_bytes,
                ),
            ] {
                if (used, reserved) != (0, 0) {
                    events.push(crate::UsageEvent::StorageDelta {
                        scope,
                        pool,
                        used,
                        reserved,
                    });
                }
            }
        }
        Ok(events)
    }

    pub(crate) async fn commit(
        self,
        mut tx: Transaction<'_, Postgres>,
        authority: &Authority,
    ) -> Result<()> {
        let events = self.deltas(&mut tx).await?;
        tx.commit().await?;
        for event in events {
            authority.usage.record(event).await;
        }
        Ok(())
    }
}

impl SpaceFiles {
    /// Accounting counters for trusted Core callers. Project Chat Files usage through the
    /// owner's visibility predicate before including it in a principal-facing response.
    pub async fn usage(
        &self,
        caller: FileCaller<'_>,
        scope: WorkspaceScope,
    ) -> Result<WorkspaceUsage> {
        let mut tx = self.begin_read().await?;
        caller
            .authorize(&self.authority, &mut tx, scope, WorkspaceAction::FileRead)
            .await?;
        Ok(workspace_usage(&mut tx, scope).await?)
    }
}

pub(super) async fn check_space_quota(
    db: &mut PgConnection,
    scope: FileNamespace,
    limits: FileLimits,
    size: i64,
    reserve: bool,
) -> Result<()> {
    quota("max_file_size_bytes", limits.max_file_size_bytes, 0, size)?;
    let additional = if reserve { size } else { 0 };
    match scope.drive {
        Drive::Workspace(workspace) => {
            let usage = intents::usage(
                db,
                WorkspaceScope {
                    organization_id: scope.organization_id,
                    workspace_id: workspace,
                },
            )
            .await?;
            quota(
                "space_files_workspace_bytes",
                limits.space_files_workspace_bytes.unwrap_or(i64::MAX),
                usage
                    .space_files_bytes
                    .saturating_add(usage.space_files_reserved_bytes),
                additional,
            )?;
        }
        Drive::Personal(owner) => {
            let (used, reserved, max): (i64, i64, Option<i64>) = sqlx::query_as(
                "SELECT m.personal_files_bytes, m.personal_files_reserved_bytes,
                 coalesce(m.personal_file_quota_bytes, o.default_personal_file_quota_bytes)
                 FROM organization_members m JOIN organizations o ON o.id=m.organization_id
                 WHERE (m.organization_id, m.account_id)=($1,$2)",
            )
            .bind(scope.organization_id)
            .bind(owner)
            .fetch_one(&mut *db)
            .await?;
            quota(
                "personal_file_quota_bytes",
                max.unwrap_or(i64::MAX),
                used.saturating_add(reserved),
                additional,
            )?;
        }
        Drive::Organization => (),
    }
    let (used, reserved) = organization_space_totals(db, scope.organization_id).await?;
    // Fold the external pool into the effective limit; each deployment reports it once per Organization.
    let maximum = limits
        .space_files_organization_bytes
        .map_or(i64::MAX, |limit| {
            limit.saturating_sub(limits.external_organization_bytes.max(0))
        });
    let current = used.saturating_add(reserved);
    // Check using the full precision of both counters, even with an unlimited Organization policy.
    if i128::from(used) + i128::from(reserved) + i128::from(additional) > i128::from(maximum) {
        return Err(FileError::Quota {
            manage_url: None,
            limit: "space_files_organization_bytes",
            max: limits.space_files_organization_bytes.unwrap_or(i64::MAX),
            current: None,
        });
    }
    debug_assert!(current.checked_add(additional).is_some());
    Ok(())
}

async fn organization_space_totals(db: &mut PgConnection, org: Uuid) -> sqlx::Result<(i64, i64)> {
    sqlx::query_as("SELECT space_files_bytes, space_files_reserved_bytes FROM organization_file_usage WHERE organization_id = $1")
        .bind(org).fetch_one(db).await
}

pub(crate) fn quota_scope(metric: &str) -> &'static str {
    match metric {
        "space_files_organization_bytes"
        | "local_staging_bytes"
        | "chat_files_reserved_bytes"
        | "chat_files_pool_bytes"
        | "chat_pending_per_actor"
        | "chat_issuance_per_window"
        | "chat_admitted_bytes_per_window" => "organization",
        "personal_file_quota_bytes" => "personal",
        _ => "workspace",
    }
}

pub(super) fn quota(limit: &'static str, max: i64, current: i64, add: i64) -> Result<()> {
    if current.checked_add(add).is_none_or(|sum| sum > max) {
        return Err(FileError::Quota {
            manage_url: None,
            limit,
            max,
            current: (quota_scope(limit) != "organization").then_some(current),
        });
    }
    Ok(())
}

pub(crate) async fn workspace_usage(
    db: &mut PgConnection,
    scope: WorkspaceScope,
) -> sqlx::Result<WorkspaceUsage> {
    Ok(sqlx::query_as(
        "SELECT * FROM workspace_usage WHERE (organization_id, workspace_id) = ($1, $2)",
    )
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .fetch_optional(db)
    .await?
    .unwrap_or_default())
}

async fn namespace_usage(
    db: &mut PgConnection,
    scope: FileNamespace,
) -> sqlx::Result<WorkspaceUsage> {
    if let Some(workspace) = scope.workspace() {
        return workspace_usage(db, workspace).await;
    }
    let (space_files_bytes, space_files_reserved_bytes) = match scope.drive {
        Drive::Personal(owner) => sqlx::query_as("SELECT personal_files_bytes, personal_files_reserved_bytes FROM organization_members WHERE (organization_id, account_id)=($1,$2)")
            .bind(scope.organization_id).bind(owner).fetch_one(db).await?,
        _ => sqlx::query_as("SELECT org_drive_bytes, org_drive_reserved_bytes FROM organization_file_usage WHERE organization_id=$1")
            .bind(scope.organization_id).fetch_one(db).await?,
    };
    Ok(WorkspaceUsage {
        space_files_bytes,
        space_files_reserved_bytes,
        ..WorkspaceUsage::default()
    })
}

/// The caller holds Organization `ReadUsage`, which grants read access to all of its non-deleted Workspaces.
pub(crate) async fn organization_usage(
    db: &mut PgConnection,
    authorizer: crate::authority::Authorizer,
    org: Uuid,
    actor: FileActor,
    retention: Option<Duration>,
) -> Result<WorkspaceUsage> {
    let (space_files_bytes, space_files_reserved_bytes) =
        organization_space_totals(db, org).await?;
    let (chat_files_bytes, chat_files_reserved_bytes) =
        chat::visible_chat_usage(db, authorizer, org, None, actor, retention).await?;
    Ok(WorkspaceUsage {
        space_files_bytes,
        space_files_reserved_bytes,
        chat_files_bytes,
        chat_files_reserved_bytes,
    })
}
