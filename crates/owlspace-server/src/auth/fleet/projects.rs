use std::collections::{HashMap, HashSet};

use owlspace_types::fleet::{
    MAX_PROJECT_DIRECTORIES, MAX_PROJECT_PATH_BYTES, MAX_PROJECT_SUGGESTION_ROOTS,
    MAX_PROJECT_SUGGESTIONS, MachineProjectDirectories, MachineProjectMapping,
    MachineProjectStatus, ProjectDirectories, ProjectDirectoriesV2, ProjectDirectory, ProjectRoot,
    ProjectSuggestion, SetAgentDefaultProject, WorkspaceProject, WorkspaceProjects,
    resolve_project_roots,
};
use sqlx::{PgConnection, Postgres, Transaction, types::Json};
use time::OffsetDateTime;
use uuid::Uuid;

use super::{MachineKindExt, check_text, load_machine};
use crate::{
    auth::{AuthError, AuthService, Result, VerifiedSession, feed},
    authority::{
        AuthorizedHuman, InviteScope, OrgRole, WorkspaceAction, WorkspaceScope,
        records::{AuditOutcome, audit},
    },
};

mod write;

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
        self.publish_directories_v2(
            bearer,
            ProjectDirectoriesV2 {
                directories: input.directories,
                suggestions: Vec::new(),
            },
        )
        .await
    }

    pub(super) async fn publish_directories_v2(
        &self,
        bearer: &str,
        input: ProjectDirectoriesV2,
    ) -> Result<()> {
        // Exact paths are opaque OS-local routing metadata. Duplicate names are legitimate;
        // a path can occur only once and must not be normalized to a different local path.
        if input.directories.len() > MAX_PROJECT_DIRECTORIES {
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
        let sources = index_suggestions(paths.len(), input.suggestions)?;
        let mut tx = self.begin().await?;
        let machine = self.fence_machine_credential(&mut tx, bearer).await?;
        self.authority()
            .check_write_access(&mut tx, machine.organization_id)
            .await?;
        sqlx::query("DELETE FROM machine_project_directories WHERE (organization_id, machine_id) = ($1, $2)")
            .bind(machine.organization_id).bind(machine.id).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO machine_project_directories (organization_id, machine_id, name, path, slot, sources)
            SELECT $1, $2, name, path, slot::smallint, sources
            FROM unnest($3::text[], $4::text[], $5::jsonb[]) WITH ORDINALITY AS directories(name, path, sources, slot)")
            .bind(machine.organization_id).bind(machine.id).bind(&names).bind(&paths).bind(&sources)
            .execute(&mut *tx).await?;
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
        let actor = self.fleet_read(&mut tx, session, scope, id).await?;
        let (directories, suggestions) =
            reported_directories(&mut tx, scope.organization_id, id, actor.account_id).await?;
        let rows: Vec<(Uuid, Uuid, String)> = sqlx::query_as(
            "SELECT project_id, root_id, path FROM workspace_project_machines
            WHERE (organization_id, workspace_id, machine_id) = ($1, $2, $3) ORDER BY project_id, root_id",
        )
        .bind(scope.organization_id)
        .bind(scope.workspace_id)
        .bind(id)
        .fetch_all(&mut *tx)
        .await?;
        let mut by_project = HashMap::<_, HashMap<_, _>>::new();
        let mappings = rows
            .into_iter()
            .map(|(project_id, root_id, path)| {
                by_project
                    .entry(project_id)
                    .or_default()
                    .insert(root_id, path.clone());
                MachineProjectMapping {
                    project_id,
                    root_id,
                    path,
                }
            })
            .collect();
        let projects = project_definitions(&mut tx, scope, None)
            .await?
            .into_iter()
            .map(|project| {
                let mappings = by_project.remove(&project.project_id).unwrap_or_default();
                MachineProjectStatus {
                    project_id: project.project_id,
                    roots: resolve_project_roots(&project.roots, &mappings, &directories),
                }
            })
            .collect();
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
                directories,
                suggestions: (!suggestions.is_empty()).then_some(suggestions),
                mappings,
                projects,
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
        Ok(WorkspaceProjects {
            projects: project_definitions(db, scope, None).await?,
            default_project_id,
        })
    }

    pub(super) async fn set_agent_default_project(
        &self,
        session: &VerifiedSession,
        scope: WorkspaceScope,
        machine_id: Uuid,
        agent_id: Uuid,
        input: SetAgentDefaultProject,
    ) -> Result<Option<OffsetDateTime>> {
        let mut tx = self.begin().await?;
        let (caller, actor) = self
            .lock_settings_workspace(&mut tx, session, scope)
            .await?;
        let machine = self
            .lock_settings_machine(&mut tx, scope, machine_id, caller, actor.organization_role)
            .await?;
        if load_machine(&mut tx, machine, false).await?.kind
            != owlspace_types::fleet::MachineKind::LocalDaemon.as_str()
        {
            return Err(AuthError::NotFound);
        }
        let current: Option<Uuid> = sqlx::query_scalar(
            "SELECT default_project_id FROM agents WHERE (organization_id,workspace_id,machine_id,id)=($1,$2,$3,$4) AND removed_at IS NULL",
        ).bind(scope.organization_id).bind(scope.workspace_id).bind(machine_id).bind(agent_id)
          .fetch_optional(&mut *tx).await?.ok_or(AuthError::NotFound)?;
        if current == input.default_project_id {
            return Ok(None);
        }
        if current != input.expected_default_project_id {
            return Err(AuthError::Conflict);
        }
        if let Some(id) = input.default_project_id {
            check_project(&mut tx, scope, id).await?;
        }
        sqlx::query("UPDATE agents SET default_project_id=$5 WHERE (organization_id,workspace_id,machine_id,id)=($1,$2,$3,$4)")
            .bind(scope.organization_id).bind(scope.workspace_id).bind(machine_id).bind(agent_id).bind(input.default_project_id)
            .execute(&mut *tx).await?;
        let superseded = crate::dispatch::supersede_routes(
            &mut tx,
            scope,
            crate::dispatch::RouteChange::AgentDefault(agent_id),
        )
        .await?;
        audit(
            &mut tx,
            InviteScope::Workspace(scope),
            actor,
            agent_id,
            AuditOutcome::Fleet("agent.default_project.set"),
        )
        .await?;
        let mut changes = crate::presence::Changes::default();
        changes.include(scope);
        changes.commit(tx).await?;
        Ok(superseded.then(OffsetDateTime::now_utc))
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
            wake = crate::authority::bump_workspace_bindings(&mut tx, scope).await?;
            if crate::dispatch::supersede_routes(
                &mut tx,
                scope,
                crate::dispatch::RouteChange::Workspace,
            )
            .await?
            {
                wake = Some(OffsetDateTime::now_utc());
            }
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
        if changed {
            self.hint_dm_projection(scope).await;
        }
        Ok(wake)
    }
}

pub(super) async fn check_project(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    id: Uuid,
) -> Result<()> {
    let exists: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM workspace_projects WHERE (organization_id, workspace_id, id) = ($1, $2, $3))")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(id).fetch_one(db).await?;
    if !exists {
        return Err(AuthError::NotFound);
    }
    Ok(())
}

fn index_suggestions(
    count: usize,
    suggestions: Vec<ProjectSuggestion>,
) -> Result<Vec<Json<Vec<ProjectSuggestion>>>> {
    if suggestions.len() > MAX_PROJECT_SUGGESTIONS {
        return Err(AuthError::Invalid);
    }
    let mut sources = vec![Json(Vec::new()); count];
    let mut groups = HashSet::new();
    for suggestion in suggestions {
        check_text(&suggestion.harness, 128, false)?;
        if let Some(name) = &suggestion.name {
            check_text(name, 128, false)?;
        }
        let Some(&primary) = suggestion.roots.first() else {
            return Err(AuthError::Invalid);
        };
        let mut distinct = HashSet::new();
        if suggestion.roots.len() > MAX_PROJECT_SUGGESTION_ROOTS
            || suggestion
                .roots
                .iter()
                .any(|&root| root >= count || !distinct.insert(root))
            || !groups.insert((
                suggestion.harness.clone(),
                suggestion.name.clone(),
                suggestion.roots.clone(),
            ))
        {
            return Err(AuthError::Invalid);
        }
        sources[primary].0.push(suggestion);
    }
    Ok(sources)
}

type DirectoryRow = (String, String, i16, Json<Vec<ProjectSuggestion>>);

async fn reported_directories(
    db: &mut PgConnection,
    organization: Uuid,
    machine: Uuid,
    account: Uuid,
) -> Result<(Vec<ProjectDirectory>, Vec<ProjectSuggestion>)> {
    let rows: Vec<DirectoryRow> = sqlx::query_as(
        "SELECT d.name, d.path, d.slot,
            CASE WHEN m.owner_account_id = $3 THEN d.sources ELSE '[]'::jsonb END
        FROM machine_project_directories d
        JOIN machines m ON (m.organization_id, m.id) = (d.organization_id, d.machine_id)
        WHERE (d.organization_id, d.machine_id) = ($1, $2) ORDER BY d.name, d.path",
    )
    .bind(organization)
    .bind(machine)
    .bind(account)
    .fetch_all(db)
    .await?;
    let indices: HashMap<_, _> = rows
        .iter()
        .enumerate()
        .filter_map(|(index, (_, _, slot, _))| {
            Some((usize::try_from(*slot).ok()?.checked_sub(1)?, index))
        })
        .collect();
    let mut suggestions = Vec::new();
    let directories = rows
        .into_iter()
        .map(|(name, path, _, sources)| {
            suggestions.extend(sources.0.into_iter().filter_map(|mut group| {
                for index in &mut group.roots {
                    *index = *indices.get(index)?;
                }
                Some(group)
            }));
            ProjectDirectory { name, path }
        })
        .collect();
    Ok((directories, suggestions))
}

type ProjectRow = (Uuid, String, i64, Uuid, Json<Vec<ProjectRoot>>);

async fn project_definitions(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    id: Option<Uuid>,
) -> Result<Vec<WorkspaceProject>> {
    let rows: Vec<ProjectRow> = sqlx::query_as(
        "SELECT p.id, p.name, p.revision, p.primary_root_id,
            jsonb_agg(jsonb_build_object('root_id', r.id, 'logical_name', r.logical_name,
                'match_name', r.match_name) ORDER BY r.position, r.id)
        FROM workspace_projects p JOIN workspace_project_roots r
          ON (r.organization_id, r.workspace_id, r.project_id) = (p.organization_id, p.workspace_id, p.id)
        WHERE (p.organization_id, p.workspace_id) = ($1, $2) AND ($3::uuid IS NULL OR p.id = $3)
        GROUP BY p.organization_id, p.workspace_id, p.id ORDER BY p.name, p.id",
    ).bind(scope.organization_id).bind(scope.workspace_id).bind(id).fetch_all(db).await?;
    Ok(rows
        .into_iter()
        .map(
            |(project_id, name, revision, primary_root_id, Json(roots))| WorkspaceProject {
                project_id,
                name,
                revision,
                primary_root_id,
                roots,
            },
        )
        .collect())
}
