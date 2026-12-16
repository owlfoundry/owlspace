use serde::Serialize;
use serde_json::json;
use sqlx::{PgConnection, Postgres, Transaction};
use time::{Date, OffsetDateTime};
use uuid::Uuid;

use crate::authority::{WorkspaceAction, WorkspaceScope};

use super::{Caller, Kanban, KanbanError, Operation, Result, Revision};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, sqlx::Type)]
#[serde(rename_all = "snake_case")]
#[sqlx(type_name = "text", rename_all = "snake_case")]
pub enum MilestoneStatus {
    #[default]
    Planned,
    Active,
    Completed,
    Cancelled,
}

#[derive(Debug, Default)]
pub struct MilestoneFields {
    pub name: String,
    pub description: String,
    pub status: MilestoneStatus,
    pub target_date: Option<Date>,
}

#[derive(Debug, Serialize, sqlx::FromRow)]
pub struct Milestone {
    pub id: Uuid,
    pub name: String,
    pub description: String,
    pub status: MilestoneStatus,
    pub target_date: Option<Date>,
    pub completed_at: Option<OffsetDateTime>,
    pub archived_at: Option<OffsetDateTime>,
    pub revision: i64,
    pub created_at: OffsetDateTime,
    pub updated_at: OffsetDateTime,
}

#[derive(Debug)]
pub struct LabelFields {
    pub name: String,
    pub color: String,
    pub description: String,
}

#[derive(Debug, Serialize, sqlx::FromRow)]
pub struct Label {
    pub id: Uuid,
    pub name: String,
    pub color: String,
    pub description: String,
    pub archived_at: Option<OffsetDateTime>,
    pub revision: i64,
    pub created_at: OffsetDateTime,
    pub updated_at: OffsetDateTime,
}

pub enum DefinitionChange<T> {
    Create(T),
    Update(Revision, T),
    Archive(Revision),
}

#[derive(Debug, Serialize)]
pub struct MutationReceipt {
    pub id: Uuid,
    pub revision: i64,
}

#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum DefinitionMutation<T> {
    Definition(T),
    Receipt(MutationReceipt),
}

impl<T> DefinitionMutation<T> {
    pub(super) fn new(read: bool, definition: T, id: Uuid, revision: i64) -> Self {
        if read {
            Self::Definition(definition)
        } else {
            Self::Receipt(MutationReceipt { id, revision })
        }
    }
}

impl Kanban<'_> {
    /// List Workspace Milestones, including archived definitions used by Cards.
    ///
    /// # Errors
    /// Returns an authority or database error.
    pub async fn list_milestones(
        &self,
        scope: WorkspaceScope,
        caller: Caller<'_>,
    ) -> Result<Vec<Milestone>> {
        let mut tx = self.auth.begin_read().await?;
        self.resolve_actor(&mut tx, scope, caller, WorkspaceAction::Read)
            .await?;
        let milestones = milestones(&mut tx, scope).await?;
        tx.commit().await?;
        Ok(milestones)
    }

    /// Read one Workspace Milestone, including an archived definition.
    ///
    /// # Errors
    /// Returns an authority, not-found, or database error.
    pub async fn get_milestone(
        &self,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        id: Uuid,
    ) -> Result<Milestone> {
        let mut tx = self.auth.begin_read().await?;
        self.resolve_actor(&mut tx, scope, caller, WorkspaceAction::Read)
            .await?;
        let row = milestone(&mut tx, scope, id).await?;
        tx.commit().await?;
        Ok(row)
    }

    /// Create, update or soft-archive a Workspace Milestone.
    ///
    /// # Errors
    /// Returns an authority, not-found, validation, revision conflict, or database error.
    pub async fn change_milestone(
        &self,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        change: DefinitionChange<MilestoneFields>,
    ) -> Result<DefinitionMutation<Milestone>> {
        let mut tx = self.auth.begin().await?;
        let replay_ttl = self
            .auth
            .authority()
            .workspace_replay_ttl(&mut tx, scope)
            .await?;
        let actor = self
            .authorize_mutation(&mut tx, scope, caller, None)
            .await?;
        let read = self.can_read(&mut tx, scope, caller).await?;
        let (row, event): (Milestone, _) = match change {
            DefinitionChange::Create(fields) => {
                check_definition(&fields.name, 128, &fields.description, 16_000)?;
                let row = sqlx::query_as("INSERT INTO milestones (organization_id,workspace_id,id,name,description,status,target_date,completed_at)
                    VALUES ($1,$2,$3,$4,$5,$6,$7,CASE WHEN $6='completed' THEN clock_timestamp() END) RETURNING *")
                    .bind(scope.organization_id).bind(scope.workspace_id).bind(Uuid::new_v4())
                    .bind(fields.name.trim()).bind(fields.description).bind(fields.status).bind(fields.target_date)
                    .fetch_one(&mut *tx).await?;
                (row, "milestone.created")
            }
            DefinitionChange::Update(expected, fields) => {
                let current = milestone(&mut tx, scope, expected.id).await?;
                check_revision(expected, current.revision, current.archived_at)?;
                check_definition(&fields.name, 128, &fields.description, 16_000)?;
                let row = sqlx::query_as("UPDATE milestones SET name=$4,description=$5,status=$6,target_date=$7,
                    completed_at=CASE WHEN $6='completed' THEN COALESCE(completed_at,clock_timestamp()) END,
                    revision=revision+1,updated_at=clock_timestamp() WHERE (organization_id,workspace_id,id)=($1,$2,$3) RETURNING *")
                    .bind(scope.organization_id).bind(scope.workspace_id).bind(expected.id)
                    .bind(fields.name.trim()).bind(fields.description).bind(fields.status).bind(fields.target_date)
                    .fetch_one(&mut *tx).await?;
                (row, "milestone.updated")
            }
            DefinitionChange::Archive(expected) => {
                let current = milestone(&mut tx, scope, expected.id).await?;
                check_revision(expected, current.revision, current.archived_at)?;
                let row = sqlx::query_as("UPDATE milestones SET archived_at=clock_timestamp(),revision=revision+1,updated_at=clock_timestamp()
                    WHERE (organization_id,workspace_id,id)=($1,$2,$3) RETURNING *")
                    .bind(scope.organization_id).bind(scope.workspace_id).bind(expected.id).fetch_one(&mut *tx).await?;
                (row, "milestone.archived")
            }
        };
        let (id, revision) = (row.id, row.revision);
        let mut op = self
            .operation(&mut tx, scope, actor)
            .with_replay_ttl(replay_ttl);
        op.definition_event("milestone", event, id, revision);
        let (_, replay) = op.flush(self.observer).await?;
        tx.commit().await?;
        replay.committed(scope);
        Ok(DefinitionMutation::new(read, row, id, revision))
    }

    /// List Workspace Labels, including archived definitions used by Cards.
    ///
    /// # Errors
    /// Returns an authority or database error.
    pub async fn list_labels(
        &self,
        scope: WorkspaceScope,
        caller: Caller<'_>,
    ) -> Result<Vec<Label>> {
        let mut tx = self.auth.begin_read().await?;
        self.resolve_actor(&mut tx, scope, caller, WorkspaceAction::Read)
            .await?;
        let labels = labels(&mut tx, scope).await?;
        tx.commit().await?;
        Ok(labels)
    }

    /// Read one Workspace Label, including an archived definition.
    ///
    /// # Errors
    /// Returns an authority, not-found, or database error.
    pub async fn get_label(
        &self,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        id: Uuid,
    ) -> Result<Label> {
        let mut tx = self.auth.begin_read().await?;
        self.resolve_actor(&mut tx, scope, caller, WorkspaceAction::Read)
            .await?;
        let row = label(&mut tx, scope, id).await?;
        tx.commit().await?;
        Ok(row)
    }

    /// Create, update or soft-archive a Workspace Label.
    ///
    /// # Errors
    /// Returns an authority, not-found, validation, name/revision conflict, or database error.
    pub async fn change_label(
        &self,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        change: DefinitionChange<LabelFields>,
    ) -> Result<DefinitionMutation<Label>> {
        let mut tx = self.auth.begin().await?;
        let replay_ttl = self
            .auth
            .authority()
            .workspace_replay_ttl(&mut tx, scope)
            .await?;
        let actor = self
            .authorize_mutation(&mut tx, scope, caller, None)
            .await?;
        let read = self.can_read(&mut tx, scope, caller).await?;
        let (row, event): (Label, _) = match change {
            DefinitionChange::Create(fields) => {
                check_label(&fields)?;
                let row = sqlx::query_as(
                    "INSERT INTO labels (organization_id,workspace_id,id,name,color,description)
                    VALUES ($1,$2,$3,$4,$5,$6) RETURNING *",
                )
                .bind(scope.organization_id)
                .bind(scope.workspace_id)
                .bind(Uuid::new_v4())
                .bind(fields.name.trim())
                .bind(fields.color)
                .bind(fields.description)
                .fetch_one(&mut *tx)
                .await
                .map_err(label_error)?;
                (row, "label.created")
            }
            DefinitionChange::Update(expected, fields) => {
                let current = label(&mut tx, scope, expected.id).await?;
                check_revision(expected, current.revision, current.archived_at)?;
                check_label(&fields)?;
                let row = sqlx::query_as("UPDATE labels SET name=$4,color=$5,description=$6,revision=revision+1,updated_at=clock_timestamp()
                    WHERE (organization_id,workspace_id,id)=($1,$2,$3) RETURNING *")
                    .bind(scope.organization_id).bind(scope.workspace_id).bind(expected.id)
                    .bind(fields.name.trim()).bind(fields.color).bind(fields.description)
                    .fetch_one(&mut *tx).await.map_err(label_error)?;
                (row, "label.updated")
            }
            DefinitionChange::Archive(expected) => {
                let current = label(&mut tx, scope, expected.id).await?;
                check_revision(expected, current.revision, current.archived_at)?;
                let row = sqlx::query_as("UPDATE labels SET archived_at=clock_timestamp(),revision=revision+1,updated_at=clock_timestamp()
                    WHERE (organization_id,workspace_id,id)=($1,$2,$3) RETURNING *")
                    .bind(scope.organization_id).bind(scope.workspace_id).bind(expected.id).fetch_one(&mut *tx).await?;
                (row, "label.archived")
            }
        };
        let (id, revision) = (row.id, row.revision);
        let mut op = self
            .operation(&mut tx, scope, actor)
            .with_replay_ttl(replay_ttl);
        op.definition_event("label", event, id, revision);
        let (_, replay) = op.flush(self.observer).await?;
        tx.commit().await?;
        replay.committed(scope);
        Ok(DefinitionMutation::new(read, row, id, revision))
    }

    /// Read the Workspace's default terminal auto-archive policy.
    ///
    /// # Errors
    /// Returns an authority, not-found, or database error.
    pub async fn get_auto_archive_policy(
        &self,
        scope: WorkspaceScope,
        caller: Caller<'_>,
    ) -> Result<Option<i32>> {
        let mut tx = self.auth.begin_read().await?;
        self.resolve_actor(&mut tx, scope, caller, WorkspaceAction::Read)
            .await?;
        let days = auto_archive_days(&mut tx, scope).await?;
        tx.commit().await?;
        Ok(days)
    }

    /// Replace the Workspace's default terminal auto-archive policy with compare-and-set.
    ///
    /// # Errors
    /// Returns an authority, validation, policy conflict, or database error.
    pub async fn set_auto_archive_policy(
        &self,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        expected_days: Option<i32>,
        days: Option<i32>,
    ) -> Result<Option<i32>> {
        let mut tx = self.auth.begin().await?;
        let actor = self
            .authorize_mutation(&mut tx, scope, caller, None)
            .await?;
        self.operation(&mut tx, scope, actor)
            .require_policy_admin()
            .await?;
        if [days, expected_days]
            .into_iter()
            .flatten()
            .any(|value| !(1..=super::cards::MAX_AUTO_ARCHIVE_DAYS).contains(&value))
        {
            return Err(KanbanError::Invalid(
                "Workspace auto-archive days must be between 1 and 3650",
            ));
        }
        let current = auto_archive_days(&mut tx, scope).await?;
        if current != expected_days {
            return Err(KanbanError::PolicyConflict { current });
        }
        if days != current {
            sqlx::query("UPDATE workspaces SET auto_archive_completed_days=$3 WHERE (organization_id,id)=($1,$2)")
                .bind(scope.organization_id).bind(scope.workspace_id).bind(days).execute(&mut *tx).await?;
        }
        tx.commit().await?;
        Ok(days)
    }
}

impl Operation<'_, '_> {
    fn definition_event(&mut self, kind: &str, event: &str, id: Uuid, revision: i64) {
        self.event(
            "workspace",
            self.scope.workspace_id,
            None,
            event,
            json!({"kind": kind, "id": id, "revision": revision}),
        );
    }
}

pub(crate) async fn milestone(
    tx: &mut Transaction<'_, Postgres>,
    scope: WorkspaceScope,
    id: Uuid,
) -> Result<Milestone> {
    sqlx::query_as("SELECT * FROM milestones WHERE (organization_id,workspace_id,id)=($1,$2,$3)")
        .bind(scope.organization_id)
        .bind(scope.workspace_id)
        .bind(id)
        .fetch_optional(&mut **tx)
        .await?
        .ok_or(KanbanError::NotFound)
}

pub(crate) async fn label(
    tx: &mut Transaction<'_, Postgres>,
    scope: WorkspaceScope,
    id: Uuid,
) -> Result<Label> {
    sqlx::query_as("SELECT * FROM labels WHERE (organization_id,workspace_id,id)=($1,$2,$3)")
        .bind(scope.organization_id)
        .bind(scope.workspace_id)
        .bind(id)
        .fetch_optional(&mut **tx)
        .await?
        .ok_or(KanbanError::NotFound)
}

pub(crate) async fn auto_archive_days(
    tx: &mut Transaction<'_, Postgres>,
    scope: WorkspaceScope,
) -> Result<Option<i32>> {
    sqlx::query_scalar(
        "SELECT auto_archive_completed_days FROM workspaces WHERE (organization_id,id)=($1,$2)",
    )
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .fetch_optional(&mut **tx)
    .await?
    .ok_or(KanbanError::NotFound)
}

fn check_revision(
    expected: Revision,
    revision: i64,
    archived_at: Option<OffsetDateTime>,
) -> Result<()> {
    expected.check(revision)?;
    if archived_at.is_some() {
        return Err(KanbanError::NotFound);
    }
    Ok(())
}

fn check_definition(
    name: &str,
    max_name: usize,
    description: &str,
    max_description: usize,
) -> Result<()> {
    if !(1..=max_name).contains(&name.trim().chars().count())
        || description.chars().count() > max_description
    {
        return Err(KanbanError::Invalid("invalid name or description"));
    }
    Ok(())
}

fn check_label(fields: &LabelFields) -> Result<()> {
    check_definition(&fields.name, 64, &fields.description, 2000)?;
    if !fields
        .color
        .strip_prefix('#')
        .is_some_and(|hex| hex.len() == 6 && hex.bytes().all(|byte| byte.is_ascii_hexdigit()))
    {
        return Err(KanbanError::Invalid(
            "Label color must be six hexadecimal digits prefixed by #",
        ));
    }
    Ok(())
}

fn label_error(error: sqlx::Error) -> KanbanError {
    if error
        .as_database_error()
        .and_then(sqlx::error::DatabaseError::constraint)
        == Some("labels_workspace_name_idx")
    {
        return KanbanError::LabelNameTaken;
    }
    error.into()
}

pub(crate) async fn milestones(
    db: &mut PgConnection,
    scope: WorkspaceScope,
) -> Result<Vec<Milestone>> {
    Ok(sqlx::query_as(
        "SELECT * FROM milestones
            WHERE (organization_id,workspace_id)=($1,$2) ORDER BY id",
    )
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .fetch_all(db)
    .await?)
}

pub(crate) async fn labels(db: &mut PgConnection, scope: WorkspaceScope) -> Result<Vec<Label>> {
    Ok(sqlx::query_as(
        "SELECT * FROM labels
            WHERE (organization_id,workspace_id)=($1,$2) ORDER BY id",
    )
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .fetch_all(db)
    .await?)
}
