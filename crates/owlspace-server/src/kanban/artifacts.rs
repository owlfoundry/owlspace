#![allow(clippy::missing_errors_doc)]

use serde_json::json;
use url::Url;
use uuid::Uuid;

use crate::{
    authority::{WorkspaceAction, WorkspaceScope},
    files::{SpaceFiles, VersionRef, intents, version_by_ref},
};

use super::{
    Caller, Kanban, KanbanError, Result, Revision, cards::find_card_with_archived,
    links::CardReference,
};

#[derive(Debug)]
pub enum ArtifactTarget {
    Version(VersionRef),
    Https(Url),
}

pub enum ArtifactChange<'a> {
    Add {
        title: &'a str,
        target: ArtifactTarget,
    },
    Remove(Uuid),
}

#[derive(Debug, sqlx::FromRow)]
pub struct Artifact {
    pub id: Uuid,
    pub title: String,
    pub path_id: Option<Uuid>,
    pub version_id: Option<Uuid>,
    pub url: Option<String>,
}

impl Kanban<'_> {
    pub async fn change_artifact(
        &self,
        files: &SpaceFiles,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        card: Revision,
        change: ArtifactChange<'_>,
    ) -> Result<super::Committed> {
        self.write_artifact(
            Some(files),
            scope,
            caller,
            CardReference::Id(card.id),
            card.expected,
            change,
        )
        .await
    }

    #[expect(
        clippy::too_many_lines,
        reason = "keep artifact admission, writes, and replay in one transaction"
    )]
    pub(crate) async fn write_artifact(
        &self,
        files: Option<&SpaceFiles>,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        card: CardReference,
        expected_revision: i64,
        change: ArtifactChange<'_>,
    ) -> Result<super::Committed> {
        let mut tx = self.auth.begin().await?;
        let removing = matches!(change, ArtifactChange::Remove(_));
        let replay_ttl = self
            .auth
            .authority()
            .workspace_replay_ttl(&mut tx, scope)
            .await?;
        let actor = self
            .authorize_locked(
                &mut tx,
                scope,
                caller,
                WorkspaceAction::Write,
                Some(&super::DispatchAccounts::direct(card, [])),
                if removing {
                    crate::authority::OrganizationWrite::Policy
                } else {
                    crate::authority::OrganizationWrite::Active
                },
            )
            .await?;
        let mut row = find_card_with_archived(&mut tx, scope, card, removing).await?;
        Revision {
            id: row.id,
            expected: expected_revision,
        }
        .check(row.revision)?;
        let mut op = self
            .operation(&mut tx, scope, actor)
            .with_replay_ttl(replay_ttl);
        let storage = if matches!(change, ArtifactChange::Remove(_)) {
            crate::files::StorageChanges::capture(op.tx, self.auth.authority(), [scope]).await?
        } else {
            crate::files::StorageChanges::default()
        };
        let mut wake = None;
        let (artifact, operation) = match change {
            ArtifactChange::Add { title, target } => {
                if title.trim().is_empty() || title.chars().count() > 200 {
                    return Err(KanbanError::Invalid("invalid artifact title"));
                }
                let (path, version, url) = match target {
                    ArtifactTarget::Version(reference) => {
                        self.resolve_actor(op.tx, scope, caller, WorkspaceAction::FileRead)
                            .await?;
                        // All version retirement and marking uses the Workspace lock already held.
                        version_by_ref(op.tx, scope, reference).await?;
                        (Some(reference.path_id), Some(reference.version_id), None)
                    }
                    ArtifactTarget::Https(url) => {
                        if url.scheme() != "https"
                            || !url.has_host()
                            || !url.username().is_empty()
                            || url.password().is_some()
                        {
                            return Err(KanbanError::Invalid("artifact link must be HTTPS"));
                        }
                        (None, None, Some(String::from(url)))
                    }
                };
                let id = Uuid::new_v4();
                sqlx::query("INSERT INTO card_artifacts (organization_id,workspace_id,card_id,id,path_id,version_id,url,title)
                    VALUES ($1,$2,$3,$4,$5,$6,$7,$8)")
                    .bind(scope.organization_id).bind(scope.workspace_id).bind(row.id).bind(id)
                    .bind(path).bind(version).bind(url).bind(title).execute(&mut **op.tx).await?;
                (id, "artifact_added")
            }
            ArtifactChange::Remove(id) => {
                let deleted: (Option<Uuid>, Option<Uuid>) = sqlx::query_as("DELETE FROM card_artifacts
                    WHERE (organization_id,workspace_id,card_id,id) = ($1,$2,$3,$4) RETURNING path_id,version_id")
                    .bind(scope.organization_id).bind(scope.workspace_id).bind(row.id).bind(id)
                    .fetch_optional(&mut **op.tx).await?.ok_or(KanbanError::NotFound)?;
                if let (Some(path_id), Some(version_id)) = deleted {
                    intents::usage(op.tx, scope).await?;
                    wake = files
                        .ok_or(KanbanError::Invalid("Space Files are unavailable"))?
                        .retire_unpinned(
                            op.tx,
                            scope,
                            VersionRef {
                                path_id,
                                version_id,
                            },
                        )
                        .await?;
                }
                (id, "artifact_removed")
            }
        };
        op.save_card(&mut row, false).await?;
        op.activity(&row, operation, json!({"artifact_id": artifact}))
            .await?;
        let source_id = op.source;
        let (hint_recipients, replay) = op.flush(self.observer).await?;
        let next_wake_at = replay.next_wake_at;
        storage.commit(tx, self.auth.authority()).await?;
        replay.committed(scope);
        if let Some(at) = wake {
            crate::jobs::record_committed_wake(at);
        }
        Ok(super::Committed {
            effective_loop_guard: None,
            id: artifact,
            revision: row.revision,
            card: None,
            card_number: None,
            run_fence: None,
            gate_id: None,
            source_id,
            hint_recipients,
            next_wake_at,
            scope,
        })
    }

    pub async fn list_artifacts(
        &self,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        card: Uuid,
    ) -> Result<Vec<Artifact>> {
        let mut tx = self.auth.begin_read().await?;
        let actor = self
            .resolve_actor(&mut tx, scope, caller, WorkspaceAction::Read)
            .await?;
        self.operation(&mut tx, scope, actor).card(card).await?;
        artifact_rows(&mut tx, scope, card).await
    }
}

pub(crate) async fn artifact_rows(
    db: &mut sqlx::PgConnection,
    scope: WorkspaceScope,
    card: Uuid,
) -> Result<Vec<Artifact>> {
    Ok(sqlx::query_as(
        "SELECT id,title,path_id,version_id,url FROM card_artifacts
        WHERE (organization_id,workspace_id,card_id) = ($1,$2,$3) ORDER BY created_at,id",
    )
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .bind(card)
    .fetch_all(db)
    .await?)
}
