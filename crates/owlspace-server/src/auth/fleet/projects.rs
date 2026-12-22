use std::collections::HashSet;

use owlspace_types::fleet::{
    MAX_PROJECT_PATH_BYTES, MachineProjectDirectories, MachineProjectMapping, ProjectDirectories,
    ProjectDirectory, WorkspaceProject, WorkspaceProjects,
};
use sqlx::{PgConnection, Postgres, Transaction};
use time::OffsetDateTime;
use uuid::Uuid;

use super::{Machine, attached, bump_bindings, check_text, lock_machine};
use crate::{
    auth::{AuthError, AuthService, Caller, Result, VerifiedSession, feed},
    authority::{
        AuthorizedHuman, InviteScope, OrgRole, WorkspaceAction, WorkspaceScope,
        records::{AuditActor, AuditOutcome, audit},
    },
    events::{self, WorkspaceEventInput},
};

fn check_project_path(path: &str) -> Result<()> {
    if path.len() > MAX_PROJECT_PATH_BYTES {
        return Err(AuthError::Invalid);
    }
    check_text(path, MAX_PROJECT_PATH_BYTES, false)
}

impl AuthService {
    pub(super) async fn publish_directories(
        &self,
        bearer: &str,
        input: ProjectDirectories,
    ) -> Result<()> {
        // Exact paths are opaque OS-local routing metadata. Duplicate names are legitimate;
        // a path can occur only once and must not be normalized to a different local path.
        if input.directories.len() > 2048 {
            return Err(AuthError::Invalid);
        }
        let mut names = Vec::with_capacity(input.directories.len());
        let mut paths = Vec::with_capacity(input.directories.len());
        let mut distinct = HashSet::new();
        for directory in &input.directories {
            check_text(&directory.name, 128, false)?;
            check_project_path(&directory.path)?;
            if !distinct.insert(directory.path.as_str()) {
                return Err(AuthError::Invalid);
            }
            names.push(directory.name.as_str());
            paths.push(directory.path.as_str());
        }
        let mut tx = self.begin().await?;
        let machine = self.fence_machine_credential(&mut tx, bearer).await?;
        self.authority()
            .check_write_access(&mut tx, machine.organization_id)
            .await?;
        sqlx::query("DELETE FROM machine_project_directories WHERE (organization_id, machine_id) = ($1, $2)")
            .bind(machine.organization_id).bind(machine.id).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO machine_project_directories (organization_id, machine_id, name, path, slot)
            SELECT $1, $2, name, path, slot::smallint FROM unnest($3::text[], $4::text[]) WITH ORDINALITY AS directories(name, path, slot)")
            .bind(machine.organization_id).bind(machine.id).bind(&names).bind(&paths).execute(&mut *tx).await?;
        tx.commit().await?;
        Ok(())
    }

    pub(super) async fn project_directories(
        &self,
        replay: &feed::Feed,
        session: &VerifiedSession,
        scope: WorkspaceScope,
        id: Uuid,
    ) -> Result<(MachineProjectDirectories, String)> {
        let (mut tx, admission) = feed::read(self, session, scope).await?;
        self.fleet_read(&mut tx, session, scope, id).await?;
        let rows: Vec<(String, String)> = sqlx::query_as(
            "SELECT name, path FROM machine_project_directories
            WHERE (organization_id, machine_id) = ($1, $2) ORDER BY name, path",
        )
        .bind(scope.organization_id)
        .bind(id)
        .fetch_all(&mut *tx)
        .await?;
        let mappings: Vec<(Uuid, String)> = sqlx::query_as(
            "SELECT project_id, path FROM workspace_project_machines
            WHERE (organization_id, workspace_id, machine_id) = ($1, $2, $3) ORDER BY project_id",
        )
        .bind(scope.organization_id)
        .bind(scope.workspace_id)
        .bind(id)
        .fetch_all(&mut *tx)
        .await?;
        let cursor = replay
            .snapshot_cursor(
                &mut tx,
                scope,
                session.account_id(),
                admission,
                Some("project"),
            )
            .await?;
        tx.commit().await?;
        Ok((
            MachineProjectDirectories {
                directories: rows
                    .into_iter()
                    .map(|(name, path)| ProjectDirectory { name, path })
                    .collect(),
                mappings: mappings
                    .into_iter()
                    .map(|(project_id, path)| MachineProjectMapping { project_id, path })
                    .collect(),
            },
            cursor,
        ))
    }

    async fn project_mutation(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        session: &VerifiedSession,
        scope: WorkspaceScope,
    ) -> Result<AuthorizedHuman> {
        let caller = self
            .fence_organization(tx, session, scope.organization_id, OrgRole::Member)
            .await?;
        self.lock_write_workspace(tx, caller, scope, WorkspaceAction::Write)
            .await
    }

    pub(super) async fn create_project(
        &self,
        caller: Caller<'_>,
        scope: WorkspaceScope,
        name: &str,
    ) -> Result<WorkspaceProject> {
        let name = name.trim();
        check_text(name, 128, false)?;
        let mut tx = self.begin().await?;
        let actor = match caller {
            Caller::Session(session) => {
                let human = self
                    .fence_organization(&mut tx, session, scope.organization_id, OrgRole::Member)
                    .await?;
                AuditActor::Human(
                    self.lock_write_workspace(&mut tx, human, scope, WorkspaceAction::Write)
                        .await?,
                )
            }
            Caller::Delegated(bearer, surface) => AuditActor::Human(
                self.authorize_bearer(&mut tx, bearer, surface, scope, WorkspaceAction::Write)
                    .await?,
            ),
            Caller::Agent(bearer) => AuditActor::Agent(
                self.authorize_agent(&mut tx, bearer, scope, WorkspaceAction::Write)
                    .await?
                    .principal_id,
            ),
            Caller::Human(_) | Caller::Managed(_) => return Err(AuthError::Unauthorized),
        };
        let replay_ttl = self
            .authority()
            .workspace_replay_ttl(&mut tx, scope)
            .await?;
        let project_id = Uuid::new_v4();
        let inserted = sqlx::query(
            "INSERT INTO workspace_projects (organization_id, workspace_id, id, name)
            VALUES ($1, $2, $3, $4) ON CONFLICT (organization_id, workspace_id, name) DO NOTHING",
        )
        .bind(scope.organization_id)
        .bind(scope.workspace_id)
        .bind(project_id)
        .bind(name)
        .execute(&mut *tx)
        .await?
        .rows_affected();
        if inserted == 0 {
            return Err(AuthError::Conflict);
        }
        let audit_event_id = audit(
            &mut tx,
            InviteScope::Workspace(scope),
            actor,
            project_id,
            AuditOutcome::Fleet("workspace.project.create"),
        )
        .await?;
        let project = WorkspaceProject {
            project_id,
            name: name.to_owned(),
        };
        let occurred_at = OffsetDateTime::now_utc();
        let entry = events::append_with_wake(
            &mut tx,
            scope,
            WorkspaceEventInput {
                event_id: Uuid::new_v4(),
                event_type: "project.created".into(),
                resource_kind: "project".into(),
                resource_id: project_id,
                resource_revision: None,
                actor_kind: if let AuditActor::Agent(_) = actor {
                    "agent"
                } else {
                    "human"
                }
                .into(),
                actor_id: match actor {
                    AuditActor::Human(human) => Some(human.account_id),
                    AuditActor::Agent(id) => Some(id),
                    AuditActor::System => None,
                },
                audit_event_id: Some(audit_event_id),
                correlation_id: None,
                causation_id: None,
                payload: serde_json::to_value(&project).map_err(|_| AuthError::Internal)?,
                occurred_at,
            },
            occurred_at + replay_ttl,
        )
        .await?;
        tx.commit().await?;
        events::ReplayEffects::one(None, entry).committed(scope);
        Ok(project)
    }

    pub(super) async fn workspace_projects(
        &self,
        replay: &feed::Feed,
        session: &VerifiedSession,
        scope: WorkspaceScope,
    ) -> Result<(WorkspaceProjects, String)> {
        let (mut tx, admission) = feed::read(self, session, scope).await?;
        let projects = Self::project_rows(&mut tx, scope).await?;
        let cursor = replay
            .snapshot_cursor(
                &mut tx,
                scope,
                session.account_id(),
                admission,
                Some("project"),
            )
            .await?;
        tx.commit().await?;
        Ok((projects, cursor))
    }

    pub(super) async fn project_rows(
        db: &mut PgConnection,
        scope: WorkspaceScope,
    ) -> Result<WorkspaceProjects> {
        let default_project_id = sqlx::query_scalar(
            "SELECT default_project_id FROM workspaces WHERE (organization_id, id) = ($1, $2)",
        )
        .bind(scope.organization_id)
        .bind(scope.workspace_id)
        .fetch_one(&mut *db)
        .await?;
        let rows: Vec<(Uuid, String)> = sqlx::query_as(
            "SELECT id, name FROM workspace_projects
            WHERE (organization_id, workspace_id) = ($1, $2) ORDER BY name, id",
        )
        .bind(scope.organization_id)
        .bind(scope.workspace_id)
        .fetch_all(&mut *db)
        .await?;
        Ok(WorkspaceProjects {
            projects: rows
                .into_iter()
                .map(|(project_id, name)| WorkspaceProject { project_id, name })
                .collect(),
            default_project_id,
        })
    }

    pub(super) async fn set_default_project(
        &self,
        session: &VerifiedSession,
        scope: WorkspaceScope,
        id: Option<Uuid>,
    ) -> Result<Option<OffsetDateTime>> {
        let mut tx = self.begin().await?;
        let actor = self.project_mutation(&mut tx, session, scope).await?;
        if let Some(id) = id {
            check_project(&mut tx, scope, id).await?;
        }
        let changed = sqlx::query(
            "UPDATE workspaces SET default_project_id = $3
            WHERE (organization_id, id) = ($1, $2) AND default_project_id IS DISTINCT FROM $3",
        )
        .bind(scope.organization_id)
        .bind(scope.workspace_id)
        .bind(id)
        .execute(&mut *tx)
        .await?
        .rows_affected()
            != 0;
        let mut wake = None;
        if changed {
            crate::dispatch::supersede_routes(
                &mut tx,
                scope,
                crate::dispatch::RouteChange::Workspace,
            )
            .await?;
            wake = crate::authority::bump_workspace_bindings(&mut tx, scope).await?;
            audit(
                &mut tx,
                InviteScope::Workspace(scope),
                actor,
                id.unwrap_or(scope.workspace_id),
                AuditOutcome::Fleet("workspace.default_project.set"),
            )
            .await?;
        }
        tx.commit().await?;
        Ok(wake)
    }

    pub(super) async fn set_mapping(
        &self,
        session: &VerifiedSession,
        scope: WorkspaceScope,
        machine: Machine,
        project: Uuid,
        path: Option<&str>,
    ) -> Result<Option<OffsetDateTime>> {
        let mut tx = self.begin().await?;
        let actor = self.project_mutation(&mut tx, session, scope).await?;
        attached(&mut tx, scope, machine.id).await?;
        self.authority
            .authorizer()
            .check_dispatch_group(&mut tx, scope, actor.principal_id, machine.id)
            .await?;
        check_project(&mut tx, scope, project).await?;
        lock_machine(&mut tx, machine).await?;
        let query = if let Some(path) = path {
            check_project_path(path)?;
            let reported: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM machine_project_directories WHERE (organization_id, machine_id, path) = ($1, $2, $3))")
                .bind(scope.organization_id).bind(machine.id).bind(path).fetch_one(&mut *tx).await?;
            if !reported { return Err(AuthError::Invalid); }
            sqlx::query("INSERT INTO workspace_project_machines (organization_id, workspace_id, machine_id, project_id, path)
                VALUES ($1, $2, $3, $4, $5) ON CONFLICT (organization_id, workspace_id, project_id, machine_id)
                DO UPDATE SET path = EXCLUDED.path WHERE workspace_project_machines.path IS DISTINCT FROM EXCLUDED.path")
        } else {
            sqlx::query("DELETE FROM workspace_project_machines WHERE (organization_id, workspace_id, machine_id, project_id) = ($1, $2, $3, $4)")
        }.bind(scope.organization_id).bind(scope.workspace_id).bind(machine.id).bind(project);
        let query = if let Some(path) = path {
            query.bind(path)
        } else {
            query
        };
        let changed = query.execute(&mut *tx).await?.rows_affected() != 0;
        let wake = if changed {
            crate::dispatch::supersede_routes(
                &mut tx,
                scope,
                crate::dispatch::RouteChange::Machine(machine.id),
            )
            .await?;
            audit(
                &mut tx,
                InviteScope::Workspace(scope),
                actor,
                project,
                AuditOutcome::Fleet("workspace.project_mapping.set"),
            )
            .await?;
            Some(bump_bindings(&mut tx, machine).await?)
        } else {
            None
        };
        tx.commit().await?;
        Ok(wake)
    }
}

async fn check_project(db: &mut PgConnection, scope: WorkspaceScope, id: Uuid) -> Result<()> {
    let exists: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM workspace_projects WHERE (organization_id, workspace_id, id) = ($1, $2, $3))")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(id).fetch_one(db).await?;
    if !exists {
        return Err(AuthError::NotFound);
    }
    Ok(())
}
