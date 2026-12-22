use serde::Serialize;
use serde_json::Value;
use sqlx::{AssertSqlSafe, PgConnection};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{
    auth::AuthService,
    authority::{AutomationLimits, WorkspaceAction, WorkspaceScope},
};

use super::{
    Anchor, AutomationError, Caller, Change, Config, Current, Mutation, Resource, Result, Revision,
    State, Write, authorize, mutate,
};

pub const EVENT_TYPES: [&str; 7] = [
    "card.created",
    "card.moved",
    "card.commented",
    "card.comment_updated",
    "card.comment_deleted",
    "card.ready_unassigned",
    "card.prerequisite_reopened",
];

#[derive(Debug, Clone, Serialize)]
pub struct EventTriggerFields {
    pub name: String,
    pub board_id: Option<Uuid>,
    pub event_type: String,
    pub to_column_id: Option<Uuid>,
    pub instructions: String,
    pub target_agent_ids: Vec<Uuid>,
}

#[derive(Debug, sqlx::FromRow)]
pub struct EventTrigger {
    pub id: Uuid,
    pub revision: i64,
    pub name: String,
    pub state: State,
    pub board_id: Option<Uuid>,
    pub event_type: String,
    pub to_column_id: Option<Uuid>,
    pub instructions: String,
    pub target_agent_ids: Vec<Uuid>,
    pub authorizer_account_id: Option<Uuid>,
    pub authorizer_principal_id: Option<Uuid>,
    pub created_at: OffsetDateTime,
    pub updated_at: OffsetDateTime,
    pub deleted_at: Option<OffsetDateTime>,
}

impl EventTrigger {
    pub(super) fn anchor(&self) -> Anchor {
        Anchor {
            board: self.board_id,
            card: None,
            column: self.to_column_id,
        }
    }
}

#[derive(Debug, sqlx::FromRow)]
pub struct TriggerRun {
    pub id: Uuid,
    pub trigger_id: Uuid,
    pub trigger_revision: i64,
    pub source_event_id: Uuid,
    pub source_event_type: String,
    pub source_event_payload: Value,
    pub source_actor_kind: String,
    pub source_actor_account_id: Option<Uuid>,
    pub source_actor_principal_id: Option<Uuid>,
    pub state: String,
    pub selected_agent_id: Option<Uuid>,
    pub instructions: String,
    pub board_id: Option<Uuid>,
    pub card_id: Option<Uuid>,
    pub authorizer_account_id: Option<Uuid>,
    pub authorizer_principal_id: Option<Uuid>,
    pub correlation_id: Uuid,
    pub causation_id: Option<Uuid>,
    pub reason: Option<String>,
    pub retry_at: Option<OffsetDateTime>,
    pub created_at: OffsetDateTime,
    pub updated_at: OffsetDateTime,
    pub terminal_at: Option<OffsetDateTime>,
}

pub struct EventTriggers<'a>(&'a AuthService);

impl<'a> EventTriggers<'a> {
    #[must_use]
    pub const fn new(auth: &'a AuthService) -> Self {
        Self(auth)
    }

    /// List visible, non-deleted trigger configurations.
    ///
    /// # Errors
    /// Returns an authorization or database error.
    pub async fn list(
        &self,
        scope: WorkspaceScope,
        caller: Caller<'_>,
    ) -> Result<Vec<EventTrigger>> {
        let mut tx = self.0.begin_read().await?;
        authorize(self.0, &mut tx, scope, caller, WorkspaceAction::Read).await?;
        Self::list_snapshot(&mut tx, scope).await
    }

    pub(crate) async fn list_snapshot(
        db: &mut PgConnection,
        scope: WorkspaceScope,
    ) -> Result<Vec<EventTrigger>> {
        let mut visible = Vec::new();
        for row in rows(db, scope, None).await? {
            if row.state != State::Deleted && row.anchor().visible(db, scope).await? {
                visible.push(row);
            }
        }
        Ok(visible)
    }

    /// Read a visible, non-deleted configuration.
    /// # Errors
    /// Returns not found for missing, deleted, or hidden triggers, or an admission error.
    pub async fn get(
        &self,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        id: Uuid,
    ) -> Result<EventTrigger> {
        let mut tx = self.0.begin_read().await?;
        authorize(self.0, &mut tx, scope, caller, WorkspaceAction::Read).await?;
        let row = visible_trigger(&mut tx, scope, id).await?;
        if row.state == State::Deleted {
            return Err(AutomationError::NotFound);
        }
        Ok(row)
    }

    /// Create a trigger, returning the original revision on an idempotent retry.
    ///
    /// # Errors
    /// Rejects invalid event filters, hidden anchors, denied authority, or exceeded policy.
    pub async fn create(
        &self,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        fields: &EventTriggerFields,
        key: &str,
    ) -> Result<Revision> {
        mutate::<Self>(
            self.0,
            scope,
            caller,
            Mutation {
                change: Change::Create,
                fence: None,
                fields: Some(fields),
                key,
            },
        )
        .await
    }

    /// Replace fields at the expected revision, preserving the trigger's state.
    ///
    /// # Errors
    /// Rejects stale revisions, invalid fields, hidden anchors, or denied authority.
    pub async fn update(
        &self,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        expected: Revision,
        fields: &EventTriggerFields,
        key: &str,
    ) -> Result<Revision> {
        mutate::<Self>(
            self.0,
            scope,
            caller,
            Mutation {
                change: Change::Update,
                fence: Some(expected),
                fields: Some(fields),
                key,
            },
        )
        .await
    }

    /// Pause the trigger and supersede its unclaimed runs.
    ///
    /// # Errors
    /// Rejects stale revisions, invalid state transitions, or denied authority.
    pub async fn pause(
        &self,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        expected: Revision,
        key: &str,
    ) -> Result<Revision> {
        self.transition(scope, caller, expected, key, Change::Pause)
            .await
    }

    /// Resume a paused trigger.
    ///
    /// # Errors
    /// Rejects stale revisions, denied authority, or exceeded policy.
    pub async fn resume(
        &self,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        expected: Revision,
        key: &str,
    ) -> Result<Revision> {
        self.transition(scope, caller, expected, key, Change::Resume)
            .await
    }

    /// Tombstone the trigger, preserving run history.
    ///
    /// # Errors
    /// Rejects stale revisions, hidden triggers, or denied authority.
    pub async fn delete(
        &self,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        expected: Revision,
        key: &str,
    ) -> Result<Revision> {
        self.transition(scope, caller, expected, key, Change::Delete)
            .await
    }

    async fn transition(
        &self,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        expected: Revision,
        key: &str,
        change: Change,
    ) -> Result<Revision> {
        mutate::<Self>(
            self.0,
            scope,
            caller,
            Mutation {
                change,
                fence: Some(expected),
                fields: None,
                key,
            },
        )
        .await
    }

    /// List visible run snapshots, including history of a deleted trigger.
    ///
    /// # Errors
    /// Returns not found for a missing or hidden configuration, or an admission error.
    pub async fn list_runs(
        &self,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        trigger_id: Uuid,
        query: &owlspace_types::automation::RunHistoryQuery,
    ) -> Result<super::RunPage<TriggerRun>> {
        let window = super::RunWindow::from_query(query)?;
        let runs = self
            .runs(scope, caller, Some(trigger_id), None, window)
            .await?;
        Ok(window.page(runs, |row| (row.created_at, row.id)))
    }

    /// Read a scoped run with its historical input and outcome.
    ///
    /// # Errors
    /// Returns not found for missing or hidden runs, or an admission error.
    pub async fn get_run(
        &self,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        trigger_id: Uuid,
        run_id: Uuid,
    ) -> Result<TriggerRun> {
        self.runs(
            scope,
            caller,
            Some(trigger_id),
            Some(run_id),
            super::RunWindow::SINGLE,
        )
        .await?
        .pop()
        .ok_or(AutomationError::NotFound)
    }

    pub(crate) async fn run_by_id(
        &self,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        run: Uuid,
    ) -> Result<TriggerRun> {
        self.runs(scope, caller, None, Some(run), super::RunWindow::SINGLE)
            .await?
            .pop()
            .ok_or(AutomationError::NotFound)
    }

    async fn runs(
        &self,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        trigger_id: Option<Uuid>,
        run_id: Option<Uuid>,
        window: super::RunWindow,
    ) -> Result<Vec<TriggerRun>> {
        let mut tx = if let Caller::Managed(managed) = caller {
            managed.begin_read(self.0, scope).await?
        } else {
            self.0.begin_read().await?
        };
        authorize(self.0, &mut tx, scope, caller, WorkspaceAction::Read).await?;
        if let Some(id) = trigger_id {
            visible_trigger(&mut tx, scope, id).await?;
        }
        super::visible_runs(
            &mut tx,
            scope,
            Resource::Trigger,
            trigger_id,
            run_id,
            window,
        )
        .await
    }
}

async fn visible_trigger(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    id: Uuid,
) -> Result<EventTrigger> {
    let row = EventTriggers::load(db, scope, id)
        .await?
        .ok_or(AutomationError::NotFound)?;
    if !row.anchor().visible(db, scope).await? {
        return Err(AutomationError::NotFound);
    }
    Ok(row)
}

async fn rows(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    id: Option<Uuid>,
) -> Result<Vec<EventTrigger>> {
    Ok(sqlx::query_as("SELECT s.*, ARRAY(SELECT t.agent_id FROM trigger_targets t
        WHERE (t.organization_id, t.workspace_id, t.trigger_id) = (s.organization_id, s.workspace_id, s.id)
        ORDER BY t.position) AS target_agent_ids FROM event_triggers s
        WHERE (s.organization_id, s.workspace_id) = ($1, $2) AND ($3::uuid IS NULL OR s.id = $3)
        ORDER BY s.created_at, s.id")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(id).fetch_all(db).await?)
}

impl Config for EventTriggers<'_> {
    const RESOURCE: Resource = Resource::Trigger;
    type Fields = EventTriggerFields;
    type Row = EventTrigger;
    type Validated = ();

    fn current(row: &EventTrigger) -> Current<'_> {
        Current {
            revision: row.revision,
            state: row.state,
            anchor: row.anchor(),
            targets: &row.target_agent_ids,
            authorizer_account: row.authorizer_account_id,
            authorizer_principal: row.authorizer_principal_id,
        }
    }

    fn requested(fields: &EventTriggerFields) -> (Anchor, &[Uuid]) {
        (
            Anchor {
                board: fields.board_id,
                card: None,
                column: fields.to_column_id,
            },
            &fields.target_agent_ids,
        )
    }

    fn validate(
        fields: Option<&EventTriggerFields>,
        _: Option<&EventTrigger>,
        _: Change,
        _: AutomationLimits,
        _: OffsetDateTime,
    ) -> Result<Self::Validated> {
        if let Some(fields) = fields {
            if fields.name.trim().is_empty() {
                return Err(AutomationError::Invalid("trigger name must not be empty"));
            }
            if !EVENT_TYPES.contains(&fields.event_type.as_str()) {
                return Err(AutomationError::Invalid("unsupported event type"));
            }
            if fields.to_column_id.is_some()
                && (fields.board_id.is_none() || fields.event_type != "card.moved")
            {
                return Err(AutomationError::Invalid(
                    "a destination Column requires a Board and a card.moved trigger",
                ));
            }
        }
        Ok(())
    }

    fn changed_fields(
        fields: Option<&EventTriggerFields>,
        old: Option<&EventTrigger>,
        change: Change,
    ) -> Vec<&'static str> {
        let Some(fields) = fields else {
            return if change == Change::Delete {
                vec!["state", "deleted_at", "authorizer"]
            } else {
                vec!["state", "authorizer"]
            };
        };
        let Some(old) = old else {
            return vec![
                "name",
                "board_id",
                "event_type",
                "to_column_id",
                "instructions",
                "target_agent_ids",
                "state",
                "authorizer",
            ];
        };
        let mut changed = vec!["authorizer"];
        for (field, differs) in [
            ("name", fields.name.trim() != old.name),
            ("board_id", fields.board_id != old.board_id),
            ("event_type", fields.event_type != old.event_type),
            ("to_column_id", fields.to_column_id != old.to_column_id),
            ("instructions", fields.instructions != old.instructions),
            (
                "target_agent_ids",
                fields.target_agent_ids != old.target_agent_ids,
            ),
        ] {
            if differs {
                changed.push(field);
            }
        }
        changed
    }

    async fn load(
        db: &mut PgConnection,
        scope: WorkspaceScope,
        id: Uuid,
    ) -> Result<Option<EventTrigger>> {
        Ok(rows(db, scope, Some(id)).await?.pop())
    }

    async fn write(
        db: &mut PgConnection,
        scope: WorkspaceScope,
        write: Write<'_, Self>,
    ) -> Result<Revision> {
        let Write {
            mutation,
            state,
            actor,
            now,
            ..
        } = write;
        let (account, principal) = actor.authorizer_ids();
        if let Some(fields) = mutation.fields {
            let id = mutation.fence.map_or_else(Uuid::new_v4, |fence| fence.id);
            let query = if mutation.change == Change::Create {
                "INSERT INTO event_triggers (organization_id, workspace_id, id, name, state, board_id, event_type, to_column_id,
                instructions, authorizer_account_id, authorizer_principal_id, created_at, updated_at)
                VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $12) RETURNING id, revision"
            } else {
                "UPDATE event_triggers SET name = $4, state = $5, board_id = $6, event_type = $7, to_column_id = $8,
                instructions = $9, authorizer_account_id = $10, authorizer_principal_id = $11, updated_at = $12,
                revision = revision + 1 WHERE (organization_id, workspace_id, id, revision) = ($1, $2, $3, $13)
                RETURNING id, revision"
            };
            let query = sqlx::query_as(AssertSqlSafe(query))
                .bind(scope.organization_id)
                .bind(scope.workspace_id)
                .bind(id)
                .bind(fields.name.trim())
                .bind(state)
                .bind(fields.board_id)
                .bind(&fields.event_type)
                .bind(fields.to_column_id)
                .bind(&fields.instructions)
                .bind(account)
                .bind(principal)
                .bind(now);
            let query = if let Some(fence) = mutation.fence {
                query.bind(fence.revision)
            } else {
                query
            };
            return Ok(query.fetch_one(db).await?);
        }
        let fence = mutation.fence.expect("transition has a revision fence");
        Ok(sqlx::query_as("UPDATE event_triggers SET state = $4, updated_at = $5, revision = revision + 1,
            deleted_at = CASE WHEN $4 = 'deleted' THEN $5 END, authorizer_account_id = $6, authorizer_principal_id = $7
            WHERE (organization_id, workspace_id, id, revision) = ($1, $2, $3, $8) RETURNING id, revision")
            .bind(scope.organization_id).bind(scope.workspace_id).bind(fence.id).bind(state).bind(now)
            .bind(account).bind(principal).bind(fence.revision).fetch_one(db).await?)
    }
}
